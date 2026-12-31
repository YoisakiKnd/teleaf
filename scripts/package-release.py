#!/usr/bin/env python3
"""Build a relocatable release archive including TDLib and non-system runtimes."""
import argparse
import gzip
import json
import os
import plistlib
import re
import shutil
import subprocess
import tarfile
import tempfile
import zipfile
from pathlib import Path
from tdlib_runtime import ROOT, METADATA, checksum, configure_console, current_platform, install


def command(*args):
    return subprocess.check_output(args, text=True).strip()


def sign_macos(target, identity=None):
    ident = (identity if identity is not None else os.environ.get('APPLE_SIGNING_IDENTITY', '')).strip()
    if ident:
        subprocess.run(
            ['codesign', '--force', '--options', 'runtime', '--timestamp', '--sign', ident, str(target)],
            check=True,
        )
        return True
    subprocess.run(['codesign', '--force', '--sign', '-', str(target)], check=True)
    return False


def notarize_macos(artifact, staple_target=None):
    ident = os.environ.get('APPLE_SIGNING_IDENTITY', '').strip()
    key_id = os.environ.get('APPLE_NOTARY_KEY_ID', '').strip()
    issuer = os.environ.get('APPLE_NOTARY_ISSUER', '').strip()
    key_path = os.environ.get('APPLE_NOTARY_KEY_PATH', '').strip()
    key_inline = os.environ.get('APPLE_NOTARY_KEY', '').strip()
    if not (ident and key_id and issuer and (key_path or key_inline)):
        return False
    temp_key = None
    try:
        if not key_path:
            fd, temp_key = tempfile.mkstemp(prefix='teleaf-notary-', suffix='.p8')
            os.chmod(temp_key, 0o600)
            with os.fdopen(fd, 'w', encoding='utf-8') as handle:
                handle.write(key_inline)
            key_path = temp_key
        subprocess.run(
            [
                'xcrun', 'notarytool', 'submit', str(artifact),
                '--key', key_path,
                '--key-id', key_id,
                '--issuer', issuer,
                '--wait',
            ],
            check=True,
        )
        if staple_target is not None:
            subprocess.run(['xcrun', 'stapler', 'staple', str(staple_target)], check=True)
        return True
    finally:
        if temp_key:
            Path(temp_key).unlink(missing_ok=True)


def sign_windows(executable):
    pfx = os.environ.get('WINDOWS_CERT_PFX', '').strip()
    password = os.environ.get('WINDOWS_CERT_PASSWORD', '').strip()
    if not (pfx and password):
        return False
    timestamp_url = os.environ.get('WINDOWS_TIMESTAMP_URL', 'http://timestamp.digicert.com').strip()
    subprocess.run(
        [
            'signtool', 'sign',
            '/f', pfx,
            '/p', password,
            '/fd', 'SHA256',
            '/tr', timestamp_url,
            '/td', 'SHA256',
            str(executable),
        ],
        check=True,
    )
    return True


def macos_dependencies(folder):
    pending = list(folder.glob('*.dylib'))
    visited = set()
    while pending:
        library = pending.pop()
        if library.name in visited:
            continue
        visited.add(library.name)
        library.chmod(0o755)
        # The first library entry is its install name, not an external dependency.
        dependencies = command('otool', '-L', str(library)).splitlines()[2:]
        for line in dependencies:
            original = line.strip().split(' (')[0]
            if original.startswith(('/usr/lib/', '/System/')):
                continue
            source = Path(original)
            target = folder / source.name
            if not target.exists():
                if not source.is_absolute() or not source.is_file():
                    raise RuntimeError(f'无法解析 macOS 运行库依赖：{original}')
                shutil.copyfile(source, target)
                pending.append(target)
            subprocess.run(['install_name_tool', '-change', original, '@loader_path/' + target.name, str(library)], check=True)
        subprocess.run(['install_name_tool', '-id', '@loader_path/' + library.name, str(library)], check=True)
    for library in folder.glob('*.dylib'):
        sign_macos(library)


def linux_dependencies(folder):
    primary = folder / 'libtdjson.so'
    output = command('ldd', str(primary))
    if 'not found' in output:
        raise RuntimeError('TDLib 缺少构建机运行库，请安装 libc++1-18/libc++abi1-18 等：\n' + output)
    # Keep glibc and loader supplied by the OS; copy the remainder by SONAME.
    system = re.compile(r'^(libc|libm|libpthread|libdl|librt|libresolv)\.so')
    for line in output.splitlines():
        match = re.match(r'\s*(\S+) => (/\S+) \(', line)
        if match and not system.match(match[1]):
            shutil.copyfile(match[2], folder / match[1])
    for library in folder.iterdir():
        subprocess.run(['patchelf', '--set-rpath', '$ORIGIN', str(library)], check=True)


def desktop_crt(executable, runtime, crt, imports):
    # The EXE's imports must resolve before main(). TDLib is loaded later
    # with LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR and can use its own directory.
    available = {dll.name.lower(): dll for dll in crt.glob('*.dll')}
    copied = set()
    for pending, destination in [([executable], executable.parent), (list(runtime.glob('*.dll')), runtime)]:
        while pending:
            for dependency in imports(pending.pop()):
                name = dependency.lower()
                if name in available and name not in copied:
                    shutil.copyfile(available[name], destination / name)
                    copied.add(name)
                    pending.append(available[name])


def windows_crt(staging, executable=None):
    base = Path(os.environ.get('ProgramFiles', 'C:/Program Files'))
    directories = sorted(base.glob('Microsoft Visual Studio/*/*/VC/Redist/MSVC/*/x64/Microsoft.VC*.CRT'))
    if not directories:
        raise RuntimeError('未找到 MSVC x64 可再分发运行库；请在安装了 Visual Studio C++ 的构建机打包')
    crt = directories[-1]
    if executable is None:
        for library in crt.glob('*.dll'):
            shutil.copyfile(library, staging / library.name)
        return

    # GitHub's MSVC runner does not necessarily put dumpbin on PATH.
    tools = sorted(crt.parents[4].glob('Tools/MSVC/*/bin/Hostx64/x64/dumpbin.exe'))
    if not tools:
        raise RuntimeError('未找到 MSVC dumpbin，无法检查桌面版运行库依赖')

    def imports(path):
        data = subprocess.check_output([tools[-1], '/nologo', '/dependents', path])
        names = [line.strip().decode('ascii') for line in data.splitlines()
                 if line.strip().lower().endswith(b'.dll') and len(line.split()) == 1]
        if not names:
            raise RuntimeError(f'无法读取 DLL 依赖：{path.name}')
        return names

    desktop_crt(executable, staging / 'tdlib', crt, imports)


def verify_windows_icon(executable):
    """NSH looks up RT_GROUP_ICON 1, not a loose .ico beside the EXE."""
    import ctypes as ct
    kernel, user = ct.windll.kernel32, ct.windll.user32
    kernel.LoadLibraryExW.restype = user.LoadImageW.restype = ct.c_void_p
    # Map the resources without running the executable or resolving any DLLs.
    module = kernel.LoadLibraryExW(str(executable), None, 0x22)
    if not module:
        raise ct.WinError()
    try:
        for size in (16, 32, 256):
            icon = user.LoadImageW(ct.c_void_p(module), ct.c_void_p(1), 1, size, size, 0)
            if not icon:
                raise RuntimeError(f'无法读取 Windows 应用图标（{size}px）')
            user.DestroyIcon(ct.c_void_p(icon))
    finally:
        kernel.FreeLibrary(ct.c_void_p(module))


def write_archive(staging, archive):
    paths = sorted(p for p in staging.rglob('*') if p.is_file())
    if archive.name.endswith('.zip'):
        with zipfile.ZipFile(archive, 'w', zipfile.ZIP_DEFLATED) as output:
            for path in paths:
                info = zipfile.ZipInfo(path.relative_to(staging).as_posix())
                info.compress_type = zipfile.ZIP_DEFLATED
                info.external_attr = (0o755 if path.name in ('teleaf.exe', 'teleaf-tui.exe') else 0o644) << 16
                with path.open('rb') as source, output.open(info, 'w') as target:
                    shutil.copyfileobj(source, target, 1024 * 1024)
    else:
        with archive.open('wb') as stream, gzip.GzipFile(fileobj=stream, mode='wb', filename='', mtime=0) as zipped, tarfile.open(fileobj=zipped, mode='w') as output:
            for path in paths:
                info = output.gettarinfo(str(path), arcname=path.relative_to(staging).as_posix())
                info.uid = info.gid = info.mtime = 0
                info.uname = info.gname = ''
                with path.open('rb') as stream:
                    output.addfile(info, stream)


def macos_app(staging, version):
    metadata = json.loads((ROOT / 'crates/teleaf-nsh/nsh.json').read_text(encoding='utf-8'))
    if metadata['version'] != version:
        raise ValueError('nsh.json 与打包版本不符')
    app = staging / 'Teleaf.app'
    contents = app / 'Contents'
    (contents / 'MacOS').mkdir(parents=True)
    (contents / 'Resources').mkdir()
    shutil.copyfile(ROOT / 'crates/teleaf-nsh/icons/Teleaf.icns', contents / 'Resources/Teleaf.icns')
    (contents / 'Info.plist').write_bytes(plistlib.dumps({
        'CFBundleName': metadata['name'], 'CFBundleIdentifier': metadata['id'],
        'CFBundleExecutable': 'teleaf', 'CFBundlePackageType': 'APPL',
        'CFBundleIconFile': 'Teleaf.icns',
        'CFBundleShortVersionString': version.split('-')[0],
        'CFBundleVersion': str(metadata['build']), 'NSHighResolutionCapable': True,
    }))
    return app


def linux_desktop(staging):
    # Match the GTK application ID and X11 WM_CLASS. Installing these files
    # is opt-in; extracting a portable archive must not modify the desktop.
    app_id = json.loads((ROOT / 'crates/teleaf-nsh/nsh.json').read_text(encoding='utf-8'))['id']
    apps = staging / 'share/applications'
    icons = staging / 'share/icons/hicolor/scalable/apps'
    for folder in (apps, icons):
        folder.mkdir(parents=True)
    shutil.copyfile(ROOT / 'crates/teleaf-nsh/icons/teleaf.svg', icons / f'{app_id}.svg')
    (apps / f'{app_id}.desktop').write_text(
        '[Desktop Entry]\nType=Application\nName=Teleaf\nExec=teleaf\nTerminal=false\n'
        f'Icon={app_id}\nStartupWMClass={app_id}\nCategories=Network;InstantMessaging;\n', encoding='utf-8')
    installer = staging / 'install-desktop-entry.sh'
    installer.write_text(
        '#!/usr/bin/env sh\n'
        'set -eu\n'
        'DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"\n'
        'DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"\n'
        'mkdir -p "$DATA_HOME/applications" "$DATA_HOME/icons/hicolor/scalable/apps"\n'
        f'sed "s|^Exec=teleaf$|Exec=$DIR/teleaf|" "$DIR/share/applications/{app_id}.desktop" > "$DATA_HOME/applications/{app_id}.desktop"\n'
        f'cp "$DIR/share/icons/hicolor/scalable/apps/{app_id}.svg" "$DATA_HOME/icons/hicolor/scalable/apps/{app_id}.svg"\n'
        'echo "Installed Teleaf desktop entry to $DATA_HOME/applications"\n',
        encoding='utf-8',
    )
    installer.chmod(0o755)


def package(binary, name, version, output, archive=None, *, native=False, create_dmg=False):
    if name != current_platform():
        raise ValueError('运行库打包和加载测试必须在同架构的本机构建机运行')
    if not re.fullmatch(r'\d+\.\d+\.\d+(?:-[a-zA-Z0-9.-]+)?', version):
        raise ValueError('无效版本号')
    output = Path(output)
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='teleaf-package-') as temporary:
        staging = Path(temporary)
        app = macos_app(staging, version) if native and name.startswith('macos-') else None
        bindir = app / 'Contents/MacOS' if app else staging
        runtime = bindir / 'tdlib'
        install(runtime, name, archive=archive)
        program = 'teleaf' if native else 'teleaf-tui'
        executable = bindir / (program + ('.exe' if name.startswith('windows-') else ''))
        shutil.copyfile(binary, executable)
        executable.chmod(0o755)
        signed_developer_id = False
        if name.startswith('macos-'):
            macos_dependencies(runtime)
            signed_developer_id = sign_macos(app or executable)
            if app:
                subprocess.run(['codesign', '--verify', '--deep', '--strict', str(app)], check=True)
        elif name.startswith('linux-'):
            linux_dependencies(runtime)
            if native:
                linux_desktop(staging)
        else:
            windows_crt(staging, executable if native else None)
            if native:
                verify_windows_icon(executable)
            sign_windows(executable)
        compact = native and name.startswith('windows-')
        if native and not compact:
            for document in ('README.md', 'FRONTEND_REVIEW.md'):
                shutil.copyfile(ROOT / 'crates/teleaf-nsh' / document, staging / document)
        elif not native:
            shutil.copytree(ROOT / 'docs', staging / 'docs')
            for document in ('README.md', 'CHANGELOG.md', 'RELEASING.md', 'MEMORY_BUDGET.md', 'PLAN.md', 'FRONTEND_REVIEW.md'):
                shutil.copyfile(ROOT / document, staging / document)
        licenses = (runtime if compact else staging) / 'LICENSES'
        shutil.copytree(ROOT / 'packaging/licenses', licenses)
        shutil.copyfile(ROOT / 'LICENSE', licenses / 'Teleaf-LICENSE.txt' if compact else staging / 'LICENSE')
        # Verify outside the project cwd, with no override pointing at developer libraries.
        environment = dict(os.environ)
        for key in ('TDLIB_PATH', 'LD_LIBRARY_PATH', 'DYLD_LIBRARY_PATH', 'DYLD_FALLBACK_LIBRARY_PATH'):
            environment.pop(key, None)
        subprocess.run([str(executable), '--check'], cwd=staging, env=environment, check=True, timeout=30)
        extension = 'zip' if name.startswith('windows-') else 'tar.gz'
        prefix = 'teleaf' if native else 'teleaf-tui'
        result = output / f'{prefix}-{version}-{name}.{extension}'
        write_archive(staging, result)
        if app and signed_developer_id:
            notarize_zip = staging / 'notarize.zip'
            subprocess.run(['ditto', '-c', '-k', '--keepParent', str(app), str(notarize_zip)], check=True)
            if notarize_macos(notarize_zip, staple_target=app):
                write_archive(staging, result)
        if app and create_dmg:
            dmg_root = staging / 'dmg-root'
            dmg_root.mkdir()
            shutil.copytree(app, dmg_root / 'Teleaf.app', symlinks=True)
            (dmg_root / 'Applications').symlink_to('/Applications')
            dmg = output / f'{prefix}-{version}-{name}.dmg'
            subprocess.run(
                ['hdiutil', 'create', '-volname', f'Teleaf {version}', '-srcfolder', str(dmg_root), '-ov', '-format', 'UDZO', str(dmg)],
                check=True,
            )
            if signed_developer_id:
                sign_macos(dmg)
                notarize_macos(dmg, staple_target=dmg)
            dmg.with_name(dmg.name + '.sha256').write_bytes(f'{checksum(dmg)}  {dmg.name}\n'.encode('ascii'))
    # macOS shasum treats the CR in Windows line endings as part of the filename.
    result.with_name(result.name + '.sha256').write_bytes(f'{checksum(result)}  {result.name}\n'.encode('ascii'))
    print(result)
    return result


if __name__ == '__main__':
    configure_console()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--native', action='store_true', help='Package the desktop GUI application instead of the TUI')
    parser.add_argument('--dmg', action='store_true', help='Also build a macOS DMG image when packaging native desktop')
    parser.add_argument('--platform', choices=METADATA['sha256'], default=current_platform())
    parser.add_argument('--version', required=True)
    parser.add_argument('--output', type=Path, default=ROOT / 'target/dist')
    parser.add_argument('--archive', type=Path)
    args = parser.parse_args()
    package(args.binary, args.platform, args.version, args.output, args.archive, native=args.native, create_dmg=args.dmg)
