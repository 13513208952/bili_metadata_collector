"""Offline acceptance check; takes the Linux collector binary as its only argument."""
import csv
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time

PROJECT = Path(__file__).resolve().parents[1]


def rows(path):
    with path.open(encoding='utf-8-sig', newline='') as file:
        return list(csv.reader(file))


def check(binary):
    with tempfile.TemporaryDirectory(dir=PROJECT / 'tmp', prefix='verify-') as directory:
        root = Path(directory)
        exe = root / 'collector'
        shutil.copy2(binary, exe)
        (root / 'tmp').mkdir()
        daemon = subprocess.Popen([exe, '--collector-daemon'], cwd=root, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        try:
            def cli(*args, stdin=None, fail=False):
                result = subprocess.run([exe, *args], cwd=PROJECT / '架构', text=True,
                                        input=stdin, capture_output=True, timeout=12)
                assert bool(result.returncode) == fail, (args, result.stdout, result.stderr)
                return result.stdout

            header = rows(PROJECT / '架构' / '表1.csv')[0]
            completed = ['9', '确认有效', '55', 'title', '2025/01/01/00/00/00', '(1|one)(2|two)',
                         'author', 'description', '10', '20', '30', '40', '50', '60', '[(1)(old)]', '(1|10)']
            partial = ['10', '确认有效'] + [''] * 14
            invalid = ['11', '62002'] + [''] * 14
            source = root / 'input, 文件.csv'

            def write(*data):
                with source.open('w', encoding='utf-8-sig', newline='') as file:
                    csv.writer(file).writerows([header, *data])

            assert '0/0' in cli('schedule')
            cli('start')  # Empty queue: never contacts Bilibili.
            cli('stop')
            cli('control', 'thread_number', '11', fail=True)
            cli('control', 'thread_number', '10')
            cli('control', 'wait_time', '3', '2', '3', '4', '5', fail=True)
            cli('control', 'wait_time', stdin='1\n2\n3\n4\n5\n')
            write(completed, partial, invalid)
            assert '新增 3' in cli('import', source)
            assert '未改动 3' in cli('import', source)
            assert '1/2' in cli('schedule')
            write(partial, ['bad'] + [''] * 15)
            cli('import', source, fail=True)
            differing = completed.copy()
            differing[3] = 'HTTP 429'
            differing[5] = '(1|new)'
            differing[7] = 'abcdefghijk'  # Same length: incoming wins.
            differing[8] = '0'  # Zero is a valid count.
            differing[14] = '0'  # New empty result replaces longer old comments.
            write(differing)
            cli('import', source)
            output = root / '成果 文件'
            cli('output', output)
            data = rows(output.with_suffix('.csv'))
            expected = completed.copy()
            expected[7], expected[8], expected[14] = differing[7], differing[8], differing[14]
            assert data == [header, expected], data
            cli('output', output, fail=True)
            backup = root / 'archive.sqlite'
            cli('control', 'backup_database', backup)
            with sqlite3.connect(backup) as db:
                assert db.execute('select count(*) from video').fetchone() == (3,)
            cli('control', 'cover_database', source, '--yes', fail=True)
            assert '1/2' in cli('schedule')
            cli('control', 'clearall_jobs', stdin='NO\n')
            assert '1/2' in cli('schedule')
            cli('control', 'clearall_jobs', stdin='YES\n')
            assert '0/0' in cli('schedule')
            assert '设置 1 线程' in cli('threads')
            cli('control', 'cover_database', backup, stdin='YES\n')
            assert '1/2' in cli('schedule')
            assert '设置 10 线程' in cli('threads')
            assert {p.name for p in (root / 'tmp').iterdir()} <= {
                'collector.lock', 'collector.sqlite', 'collector.sqlite-wal', 'collector.sqlite-shm', 'service.log'}, list((root / 'tmp').iterdir())
            # End this test instance only, then verify SQLite and settings survive a real daemon restart.
            daemon.terminate()
            daemon.wait(4)
            daemon = subprocess.Popen([exe, '--collector-daemon'], cwd=root, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
            assert '1/2' in cli('schedule')
            assert '设置 10 线程' in cli('threads')
        finally:
            if daemon.poll() is None:
                daemon.terminate()
            _, stderr = daemon.communicate(timeout=4)
            if stderr:
                print(stderr.decode(errors='replace'), file=sys.stderr)
    print('PASS: portable IPC, CSV merge/validation/export, SQLite backup/cover/reset, persistent settings')


if __name__ == '__main__':
    check(Path(sys.argv[1]).resolve())
