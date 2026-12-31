#!/usr/bin/env python3
"""Offline packaging tests: verified extraction, platform manifests and archive layout."""
import importlib.util
import json
import os
import plistlib
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch
from tdlib_runtime import checksum, extract, verify_mobile

ROOT = Path(__file__).resolve().parents[1]


def module(name):
    spec = importlib.util.spec_from_file_location(name.replace('-', '_'), ROOT / 'scripts' / f'{name}.py')
    loaded = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(loaded)
    return loaded


packages = module('generate-packages')
release = module('package-release')


class PackagingTests(unittest.TestCase):
    def test_installer_reports_errors_with_legacy_console_encoding(self):
        with tempfile.TemporaryDirectory() as folder:
            archive = Path(folder) / 'bad.zip'
            archive.write_bytes(b'not a verified runtime')
            environment = dict(os.environ, PYTHONIOENCODING='cp1252', PYTHONUTF8='0')
            result = subprocess.run(
                [sys.executable, str(ROOT / 'scripts/install-tdlib.py'),
                 '--platform', 'windows-x86_64', '--archive', str(archive),
                 '--dest', str(Path(folder) / 'runtime')],
                env=environment, capture_output=True,
            )
            self.assertEqual(result.returncode, 1)
            self.assertIn('TDLib 安装失败', result.stderr.decode('utf-8'))
            self.assertNotIn(b'UnicodeEncodeError', result.stderr)
            self.assertFalse((Path(folder) / 'runtime').exists())

    def test_download_handles_legacy_console_encoding(self):
        # Reproduce the Windows CI pipe encoding with an offline download fixture.
        code = '''
import hashlib, io, sys, tempfile, zipfile
from pathlib import Path
from unittest.mock import patch
from unittest.mock import patch
sys.path.insert(0, str(Path(sys.argv[1]).parent))
import tdlib_runtime
data = io.BytesIO()
with zipfile.ZipFile(data, 'w') as z:
    z.writestr('tdlib/bin/tdjson.dll', b'runtime')
payload = data.getvalue()
tdlib_runtime.METADATA['sha256']['windows-x86_64'] = hashlib.sha256(payload).hexdigest()
tdlib_runtime.configure_console()
with tempfile.TemporaryDirectory() as folder:
    with patch('urllib.request.urlopen', return_value=io.BytesIO(payload)):
        result = tdlib_runtime.install(Path(folder) / 'runtime', 'windows-x86_64', cache=Path(folder) / 'cache')
        assert result.read_bytes() == b'runtime'
'''
        result = subprocess.run(
            [sys.executable, '-c', code, str(ROOT / 'scripts/package-release.py')],
            env=dict(os.environ, PYTHONIOENCODING='cp1252', PYTHONUTF8='0'), capture_output=True,
        )
        self.assertEqual(result.returncode, 0, result.stderr.decode('utf-8', errors='replace'))
        self.assertIn('下载 TDLib', result.stdout.decode('utf-8'))

    def test_bad_checksum_never_replaces_existing_runtime(self):
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            archive = folder / 'runtime.zip'
            with zipfile.ZipFile(archive, 'w') as z:
                z.writestr('tdlib/lib/libtdjson.dylib', b'new')
            destination = folder / 'installed'
            destination.mkdir()
            (destination / 'libtdjson.dylib').write_bytes(b'old')
            with self.assertRaises(ValueError):
                extract(archive, destination, 'macos-aarch64', '0' * 64)
            self.assertEqual((destination / 'libtdjson.dylib').read_bytes(), b'old')

    def test_extracts_only_runtimes_and_keeps_windows_dependencies(self):
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            archive = folder / 'runtime.zip'
            with zipfile.ZipFile(archive, 'w') as z:
                for name in ('tdjson.dll', 'zlib1.dll', 'libcrypto-3-x64.dll', 'libssl-3-x64.dll'):
                    z.writestr('tdlib/bin/' + name, b'runtime')
                z.writestr('tdlib/bin/../../outside.dll', b'bad')
                z.writestr('tdlib/bin/C:\\outside.dll', b'bad')
                z.writestr('tdlib/lib/large-static.lib', b'ignore')
            target = folder / 'installed'
            extract(archive, target, 'windows-x86_64', checksum(archive))
            self.assertEqual({p.name for p in target.iterdir()}, {'tdjson.dll', 'zlib1.dll', 'libcrypto-3-x64.dll', 'libssl-3-x64.dll'})
            self.assertFalse((folder / 'outside.dll').exists())

    def test_missing_primary_does_not_install_partial_files(self):
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            archive = folder / 'runtime.zip'
            with zipfile.ZipFile(archive, 'w') as z:
                z.writestr('tdlib/bin/zlib1.dll', b'runtime')
            target = folder / 'installed'
            with self.assertRaises(ValueError):
                extract(archive, target, 'windows-x86_64', checksum(archive))
            self.assertFalse(target.exists())

    def test_generated_urls_hashes_and_homebrew_syntax(self):
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            for platform in packages.PLATFORMS:
                extension = 'zip' if platform.startswith('windows-') else 'tar.gz'
                (folder / f'teleaf-0.5.0-{platform}.{extension}').write_bytes(platform.encode())
            formula, manifest, cask, linux_desktop, deb_control = packages.generate(
                'example/teleaf', '0.5.0', folder, folder / 'generated'
            )
            value = json.loads(manifest.read_text())
            self.assertEqual(value['bin'], 'teleaf.exe')
            self.assertEqual(value['shortcuts'], [['teleaf.exe', 'Teleaf']])
            self.assertEqual(value['license'], 'MIT')
            self.assertEqual(value['architecture']['64bit']['hash'], checksum(folder / 'teleaf-0.5.0-windows-x86_64.zip'))
            self.assertIn('example/teleaf/releases/download/v0.5.0/teleaf-0.5.0-windows-x86_64.zip', value['architecture']['64bit']['url'])
            self.assertEqual(len((folder / 'SHA256SUMS').read_text().splitlines()), 5)
            with self.assertRaises(FileNotFoundError):
                packages.generate('example/teleaf', '0.5.0', folder, folder / 'generated', tui=True)
            for archive in list(folder.glob('teleaf-0.5.0-*')):
                archive.with_name(archive.name.replace('teleaf-', 'teleaf-tui-', 1)).write_bytes(b'tui')
            generated = packages.generate('example/teleaf', '0.5.0', folder, folder / 'generated', tui=True)
            self.assertEqual(len(generated), 7)
            _, _, cask, linux_desktop, deb_control, tui_formula, tui_manifest = generated
            self.assertEqual(len((folder / 'SHA256SUMS').read_text().splitlines()), 10)
            self.assertEqual(json.loads(manifest.read_text()), value)
            tui_value = json.loads(tui_manifest.read_text())
            self.assertEqual(tui_value['bin'], 'teleaf-tui.exe')
            self.assertEqual(tui_value['license'], 'MIT')
            self.assertIn('teleaf-tui-0.5.0-windows-x86_64.zip', tui_value['architecture']['64bit']['url'])
            cask_text = cask.read_text()
            self.assertIn('cask "teleaf"', cask_text)
            self.assertIn('app "Teleaf.app"', cask_text)
            self.assertIn('teleaf-#{version}-macos-#{arch}.tar.gz', cask_text)
            self.assertIn('Exec=teleaf\n', linux_desktop.read_text())
            self.assertIn('StartupWMClass=com.yoisakiknd.teleaf', linux_desktop.read_text())
            self.assertIn('Package: teleaf', deb_control.read_text())
            self.assertIn('Teleaf.app/Contents/MacOS/teleaf', formula.read_text())
            self.assertEqual(formula.read_text().count('sha256 "'), 4)
            self.assertIn('class TeleafTui < Formula', tui_formula.read_text())
            self.assertIn('bin.install_symlink libexec/"teleaf-tui"', tui_formula.read_text())
            self.assertEqual(tui_formula.read_text().count('sha256 "'), 4)
            if shutil.which('ruby'):
                subprocess.run(['ruby', '-c', str(formula)], check=True, stdout=subprocess.DEVNULL)
                subprocess.run(['ruby', '-c', str(tui_formula)], check=True, stdout=subprocess.DEVNULL)
                subprocess.run(['ruby', '-c', str(cask)], check=True, stdout=subprocess.DEVNULL)
            with self.assertRaises(ValueError):
                packages.generate('bad"/repo', '0.5.0', folder, folder / 'bad')
            with self.assertRaises(FileNotFoundError):
                packages.generate('example/teleaf', '9.9.9', folder, folder / 'missing')

    def test_macos_tui_package_only_stages_executable_runtime_and_docs(self):
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            binary = folder / 'teleaf-tui'
            binary.write_bytes(b'executable')
            obsolete = folder / 'obsolete.app'
            obsolete.mkdir()
            (obsolete / 'Info.plist').write_bytes(b'old bundle')

            def install_fixture(runtime, *_args, **_kwargs):
                runtime.mkdir()
                (runtime / 'libtdjson.dylib').write_bytes(b'runtime')

            replacements = dict(current_platform=lambda: 'macos-aarch64',
                                install=install_fixture, macos_dependencies=lambda _runtime: None)
            with patch.multiple(release, **replacements), patch.object(release.subprocess, 'run'):
                archive = release.package(binary, 'macos-aarch64', '0.5.0', folder)
            self.assertEqual(archive.name, 'teleaf-tui-0.5.0-macos-aarch64.tar.gz')
            with tarfile.open(archive) as package:
                names = package.getnames()
                self.assertIn('teleaf-tui', names)
                self.assertIn('tdlib/libtdjson.dylib', names)
                self.assertFalse(any('.app/' in name for name in names))

    def test_windows_desktop_crt_follows_imports_and_keeps_exe_dependencies_at_root(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            vc = root / 'Microsoft Visual Studio/2022/Enterprise/VC'
            crt = vc / 'Redist/MSVC/14.42/x64/Microsoft.VC143.CRT'
            crt.mkdir(parents=True)
            dumpbin = vc / 'Tools/MSVC/14.42/bin/Hostx64/x64/dumpbin.exe'
            dumpbin.parent.mkdir(parents=True)
            dumpbin.touch()
            staging = root / 'staging'
            runtime = staging / 'tdlib'
            runtime.mkdir(parents=True)
            exe = staging / 'teleaf.exe'
            exe.touch()
            (runtime / 'tdjson.dll').touch()
            for name in ('vcruntime140.dll', 'msvcp140.dll', 'vcruntime140_1.dll', 'unused.dll'):
                (crt / name).write_bytes(name.encode())
            imports = {
                exe.name: ['KERNEL32.dll', 'VCRUNTIME140.dll'],
                'tdjson.dll': ['MSVCP140.dll'],
                'msvcp140.dll': ['VCRUNTIME140_1.dll', 'VCRUNTIME140.dll'],
                'vcruntime140_1.dll': ['VCRUNTIME140.dll'],
                'vcruntime140.dll': ['KERNEL32.dll'],
            }

            def dependents(args):
                self.assertEqual(args[:-1], [dumpbin, '/nologo', '/dependents'])
                path = args[-1]
                lines = [f'Dump of file {path}', *(f'    {dll}' for dll in imports[path.name])]
                return '\r\n'.join(lines).encode()

            with patch.dict(os.environ, ProgramFiles=str(root)), \
                    patch.object(release.subprocess, 'check_output', side_effect=dependents):
                release.windows_crt(staging, exe)
            self.assertEqual({p.name for p in staging.iterdir()}, {exe.name, 'vcruntime140.dll', 'tdlib'})
            self.assertEqual({p.name for p in runtime.iterdir()},
                             {'tdjson.dll', 'msvcp140.dll', 'vcruntime140_1.dll'})

    def test_native_desktop_is_separate_and_relocatable(self):
        metadata = json.loads((ROOT / 'crates/teleaf-nsh/nsh.json').read_text(encoding='utf-8'))
        version = metadata['version']
        for platform, library in [('macos-aarch64', 'libtdjson.dylib'),
                                  ('linux-x86_64', 'libtdjson.so'), ('windows-x86_64', 'tdjson.dll')]:
            with self.subTest(platform=platform), tempfile.TemporaryDirectory() as folder:
                folder = Path(folder)
                binary = folder / 'sample'
                binary.write_bytes(b'GUI')

                def install_fixture(runtime, *_args, **_kwargs):
                    runtime.mkdir()
                    (runtime / library).write_bytes(b'runtime')

                replacements = dict(current_platform=lambda: platform, install=install_fixture,
                                    macos_dependencies=lambda _: None, linux_dependencies=lambda _: None,
                                    windows_crt=lambda *_: None, verify_windows_icon=lambda *_: None)
                clean_env = {k: v for k, v in os.environ.items()
                             if not k.startswith(('APPLE_', 'WINDOWS_CERT_'))}
                with patch.dict(os.environ, clean_env, clear=True), \
                        patch.multiple(release, **replacements), \
                        patch.object(release.subprocess, 'run') as run:
                    archive = release.package(binary, platform, version, folder, native=True)
                self.assertTrue(archive.name.startswith(f'teleaf-{version}-{platform}.'))
                self.assertNotIn('preview', archive.name)
                self.assertNotIn('desktop', archive.name)
                self.assertEqual(archive.with_name(archive.name + '.sha256').read_bytes(),
                                 f'{checksum(archive)}  {archive.name}\n'.encode('ascii'))
                unpacked = folder / 'unpacked'
                shutil.unpack_archive(archive, unpacked)
                if platform.startswith('windows-'):
                    self.assertEqual({p.name for p in unpacked.iterdir()}, {'teleaf.exe', 'tdlib'})
                    licenses = unpacked / 'tdlib/LICENSES'
                    self.assertEqual((licenses / 'Teleaf-LICENSE.txt').read_bytes(), (ROOT / 'LICENSE').read_bytes())
                    for source in (ROOT / 'packaging/licenses').glob('*.txt'):
                        self.assertEqual((licenses / source.name).read_bytes(), source.read_bytes())
                else:
                    self.assertTrue((unpacked / 'LICENSE').is_file())
                    self.assertTrue((unpacked / 'LICENSES/TDLib-LICENSE.txt').is_file())
                bindir = unpacked
                if platform.startswith('macos-'):
                    contents = unpacked / 'Teleaf.app/Contents'
                    info = plistlib.loads((contents / 'Info.plist').read_bytes())
                    self.assertEqual(info['CFBundleIdentifier'], metadata['id'])
                    self.assertEqual(info['CFBundleExecutable'], 'teleaf')
                    icon = contents / 'Resources' / info['CFBundleIconFile']
                    self.assertEqual(icon.read_bytes(), (ROOT / 'crates/teleaf-nsh/icons/Teleaf.icns').read_bytes())
                    self.assertEqual(icon.read_bytes()[:4], b'icns')
                    bindir = contents / 'MacOS'
                elif platform.startswith('linux-'):
                    app_id = metadata['id']
                    desktop = unpacked / 'share/applications' / f'{app_id}.desktop'
                    self.assertIn('Exec=teleaf\n', desktop.read_text(encoding='utf-8'))
                    self.assertIn(f'Icon={app_id}\n', desktop.read_text(encoding='utf-8'))
                    self.assertIn(f'StartupWMClass={app_id}\n', desktop.read_text(encoding='utf-8'))
                    icon = unpacked / 'share/icons/hicolor/scalable/apps' / f'{app_id}.svg'
                    self.assertEqual(icon.read_bytes(), (ROOT / 'crates/teleaf-nsh/icons/teleaf.svg').read_bytes())
                    self.assertTrue((unpacked / 'install-desktop-entry.sh').is_file())
                program = 'teleaf.exe' if platform.startswith('windows-') else 'teleaf'
                self.assertEqual((bindir / program).read_bytes(), b'GUI')
                self.assertEqual((bindir / 'tdlib' / library).read_bytes(), b'runtime')
                checked, arg = run.call_args.args[0]
                self.assertEqual((Path(checked).name, arg), (program, '--check'))

    def test_code_signing_and_notarization_with_adhoc_fallback(self):
        with tempfile.TemporaryDirectory() as folder:
            target = Path(folder) / 'Teleaf.app'
            target.mkdir()
            clean_env = {k: v for k, v in os.environ.items()
                         if not k.startswith(('APPLE_', 'WINDOWS_CERT_'))}
            with patch.dict(os.environ, clean_env, clear=True), \
                    patch.object(release.subprocess, 'run') as run:
                self.assertFalse(release.sign_macos(target))
                self.assertEqual(run.call_args.args[0], ['codesign', '--force', '--sign', '-', str(target)])
                self.assertFalse(release.notarize_macos(target))
                self.assertFalse(release.sign_windows(target))

            signed_env = {
                'APPLE_SIGNING_IDENTITY': 'Developer ID Application: Teleaf (TEAM123)',
                'APPLE_NOTARY_KEY': '-----BEGIN PRIVATE KEY-----\ntest\n-----END PRIVATE KEY-----',
                'APPLE_NOTARY_KEY_ID': 'KEY123',
                'APPLE_NOTARY_ISSUER': 'ISSUER123',
                'WINDOWS_CERT_PFX': str(Path(folder) / 'cert.pfx'),
                'WINDOWS_CERT_PASSWORD': 'secret',
            }
            with patch.dict(os.environ, signed_env, clear=True), \
                    patch.object(release.subprocess, 'run') as run:
                self.assertTrue(release.sign_macos(target))
                self.assertIn('--options', run.call_args.args[0])
                self.assertIn('runtime', run.call_args.args[0])
                self.assertTrue(release.notarize_macos(target, staple_target=target))
                cmds = [call.args[0] for call in run.call_args_list]
                self.assertTrue(any(c[:3] == ['xcrun', 'notarytool', 'submit'] for c in cmds))
                self.assertTrue(any(c[:3] == ['xcrun', 'stapler', 'staple'] for c in cmds))
                self.assertTrue(release.sign_windows(target))
                self.assertEqual(run.call_args.args[0][:2], ['signtool', 'sign'])

    def test_mobile_tdlib_verification(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            with self.assertRaises(ValueError):
                verify_mobile(root, target='ios-xcframework')
            (root / 'TDLib.xcframework/ios-arm64').mkdir(parents=True)
            (root / 'TDLib.xcframework/Info.plist').write_bytes(b'plist')
            (root / 'TDLib.xcframework/ios-arm64/libtdjson.a').write_bytes(b'static-tdlib')
            (root / 'jniLibs/arm64-v8a').mkdir(parents=True)
            (root / 'jniLibs/arm64-v8a/libtdjson.so').write_bytes(b'android-arm64')
            (root / 'jniLibs/x86_64').mkdir(parents=True)
            (root / 'jniLibs/x86_64/libtdjson.so').write_bytes(b'android-x64')
            checked = verify_mobile(root)
            self.assertEqual(set(checked.keys()), {'ios-xcframework', 'android-arm64-v8a', 'android-x86_64'})
            result = subprocess.run(
                [sys.executable, str(ROOT / 'scripts/install-tdlib.py'), '--verify-mobile', str(root)],
                capture_output=True, text=True, check=True,
            )
            self.assertIn('移动端 TDLib 校验通过 [ios-xcframework]', result.stdout)

    def test_archive_keeps_runtime_next_to_executable(self):
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            staging = folder / 'stage'
            (staging / 'tdlib').mkdir(parents=True)
            (staging / 'teleaf.exe').write_bytes(b'executable')
            (staging / 'tdlib/tdjson.dll').write_bytes(b'runtime')
            archive = folder / 'teleaf.zip'
            release.write_archive(staging, archive)
            with zipfile.ZipFile(archive) as z:
                self.assertEqual(set(z.namelist()), {'teleaf.exe', 'tdlib/tdjson.dll'})
                self.assertEqual(z.read('tdlib/tdjson.dll'), b'runtime')


if __name__ == '__main__':
    unittest.main()
