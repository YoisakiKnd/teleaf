#!/usr/bin/env python3
"""Sample an isolated Unix demo PTY or observe an existing PID without input.
Requires psutil in the measurement environment only. Writes JSON lines.
"""
import argparse
import json
import runpy
import sys
import tempfile
import time
from pathlib import Path

import psutil

ROOT = Path(__file__).resolve().parents[1]


def sampler(pid, footprint=False):
    process = psutil.Process(pid)
    memory = runpy.run_path(str(ROOT/'scripts/measure-memory.py'))['memory'] if footprint else None
    start = time.monotonic()
    previous = None

    def sample(stage, **extra):
        nonlocal previous
        if not process.is_running():
            raise RuntimeError('Process exited or PID was reused')
        stats = memory(pid) if memory else {}
        with process.oneshot():
            stats['rss_MiB'] = round(process.memory_info().rss / 2**20, 2)
            stats['threads'] = process.num_threads()
            if sys.platform == 'win32':
                stats['handles'] = process.num_handles()
            else:
                stats['fds'] = process.num_fds()
            cpu = process.cpu_times()
        now = time.monotonic()
        seconds = cpu.user + cpu.system
        if previous:
            stats['cpu_percent_one_core'] = round(100 * (seconds - previous[1]) / (now - previous[0]), 4)
        previous = now, seconds
        print(json.dumps(dict(stage=stage, elapsed=round(now-start, 3), cpu_seconds=round(seconds, 6),
                              **stats, **extra)), flush=True)

    return sample


def observe(seconds, interval, sample, wait):
    end = time.monotonic() + seconds
    while (remaining := end - time.monotonic()) > 0:
        wait(min(interval, remaining))
        sample()


def demo(args):
    terminal = runpy.run_path(str(ROOT/'scripts/test-login-recovery-pty.py'))['Terminal']
    with tempfile.TemporaryDirectory(prefix='teleaf-soak-') as folder:
        t = terminal(folder, args=('--demo',), width=180, height=44, executable=args.binary.resolve(),
                     environment={'TG_CELL_SIZE': '20x40', 'TMPDIR': folder})
        try:
            measure = sampler(t.pid, footprint=sys.platform == 'darwin')

            def sample(stage):
                measure(stage, output_bytes=len(t.output))
                t.output.clear()

            def open_chat():
                t.click(10, 3)
                t.wait('图片直接放在这条消息里')
                t.send(b'kkk')  # Select the detail image.
                t.read(.3)

            t.wait_demo_ready()
            sample('chat-list')
            open_chat()
            sample('inline')
            for cycle in range(1, args.cycles + 1):
                t.send(b'v')
                t.wait('媒体预览')
                t.send(b'+')
                for _ in range(25):
                    zoom = t.read(.2)
                    if '▀'.encode() in zoom or '▄'.encode() in zoom:
                        break
                else:
                    raise RuntimeError('No zoomed pixels')
                t.send(b'q')
                t.wait('图片直接放在这条消息里')
                if cycle % 10 == 0 or cycle == args.cycles:
                    for key, title in [(b'/', '搜索关键词'), (b'\x0f', '发送原文件')]:
                        t.send(key)
                        t.wait(title)
                        t.send(b'\x1b')
                        t.read(.2)
                    t.send(b'\x1b[O')  # Focus out and back in.
                    t.read(.1)
                    t.send(b'\x1b[I')
                    t.click(10, 5)
                    t.wait('项目公告')
                    open_chat()
                    sample(f'cycle-{cycle}')
            t.read(1)
            sample('settled')
            observe(args.seconds, args.interval, lambda: sample('idle'), t.read)
            t.close()
            if any(Path(folder).iterdir()):
                raise RuntimeError('Demo left files after normal exit')
            print(json.dumps({'stage': 'clean-exit'}))
        finally:
            t.cleanup()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    target = parser.add_mutually_exclusive_group()
    target.add_argument('--pid', type=int, help='Read only; does not send input or stop the process')
    target.add_argument('--binary', type=Path, default=ROOT/'target/release/teleaf-tui')
    parser.add_argument('--cycles', type=int, default=50, help='Demo preview cycles')
    parser.add_argument('--seconds', type=int, default=70, help='Idle or PID observation duration')
    parser.add_argument('--interval', type=int, default=10, help='Seconds between observations')
    args = parser.parse_args()
    if min(args.seconds, args.interval, args.cycles) <= 0:
        parser.error('Durations and cycle count must be positive')
    if args.pid is not None:
        sample = sampler(args.pid)
        sample('start')
        observe(args.seconds, args.interval, lambda: sample('observe'), time.sleep)
    elif sys.platform == 'win32':
        parser.error('Windows requires --pid')
    else:
        demo(args)


if __name__ == '__main__':
    main()
