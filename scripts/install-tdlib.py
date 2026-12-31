#!/usr/bin/env python3
"""Install a verified TDLib runtime for source builds on macOS/Linux/Windows."""
import argparse
import sys
from pathlib import Path
from tdlib_runtime import ROOT, METADATA, configure_console, install, verify_mobile

configure_console()
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--dest', type=Path, default=ROOT / 'target/tdlib')
parser.add_argument('--platform', choices=METADATA['sha256'])
parser.add_argument('--archive', type=Path, help='Reuse a local archive; SHA-256 is still checked')
parser.add_argument('--verify-mobile', type=Path, help='Verify a mobile TDLib build directory (iOS xcframework / Android jniLibs)')
parser.add_argument('--mobile-target', choices=list(METADATA.get('mobile', {}).keys()), help='Verify a single mobile target')
args = parser.parse_args()
try:
    if args.verify_mobile:
        checked = verify_mobile(args.verify_mobile, target=args.mobile_target)
        for target_name, items in checked.items():
            print(f'移动端 TDLib 校验通过 [{target_name}]：{len(items)} 个文件')
    else:
        print(f'已安装 {install(args.dest, args.platform, archive=args.archive)}')
except (OSError, ValueError) as error:
    print(f'TDLib 安装失败：{error}', file=sys.stderr)
    sys.exit(1)
