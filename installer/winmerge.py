"""Fetch verified, pinned upstream artifacts at packaging time only (run with python -I)."""
import hashlib
import io
import struct
import zipfile
import pathlib
import shutil
import sys
import tempfile
import urllib.request

VERSION = '2.16.60.2'
ARTIFACTS = {
    'x64-exe.zip': (800672217, 26450682, 'efffb5e08fa0e4fa8035ea57dac811a2d23927063baa6e63998fa8b621b27934'),
    'full-src.7z': (800664136, 41409872, 'dc916ae0b80b324a729f643b1a940564886eaf3e023f8657c27898bc347bf376'),
}
ROOT = pathlib.Path(__file__).resolve().parents[1] / 'target' / 'winmerge' / VERSION


def verify(path, length, digest):
    if path.resolve() != path or path.stat().st_size != length or hashlib.sha256(path.read_bytes()).hexdigest() != digest:
        raise SystemExit(f'Untrusted or incomplete WinMerge archive: {path.name}')


def prepare(suffix, output=None):
    asset, length, digest = ARTIFACTS[suffix]
    name = f'winmerge-{VERSION}-{suffix}'
    dest = ROOT / name
    if not dest.exists():
        ROOT.mkdir(exist_ok=True, parents=True)
        with tempfile.TemporaryDirectory(dir=ROOT) as tmp:
            path = pathlib.Path(tmp) / name
            url = f'https://api.github.com/repos/WinMerge/winmerge/releases/assets/{asset}'
            request = urllib.request.Request(url, headers={'Accept': 'application/octet-stream', 'User-Agent': 'ReleaseBuilder'})
            with urllib.request.urlopen(request, timeout=120) as response, path.open('xb') as file:
                remaining = length + 1
                while remaining and (data := response.read(min(262144, remaining))):
                    file.write(data)
                    remaining -= len(data)
            verify(path, length, digest)
            path.rename(dest)
    verify(dest, length, digest)
    if output is not None:
        target = output / name
        with target.open('xb') as file, dest.open('rb') as source:
            shutil.copyfileobj(source, file)
        verify(target, length, digest)
    print('Verified:', name, digest, flush=True)


if __name__ == '__main__':
    if len(sys.argv) == 1:
        for suffix in ARTIFACTS:
            prepare(suffix)
    elif len(sys.argv) == 3 and sys.argv[1] == '--verify-payload':
        archive = ROOT / f'winmerge-{VERSION}-x64-exe.zip'
        _, length, digest = ARTIFACTS['x64-exe.zip']
        verify(archive, length, digest)
        data = pathlib.Path(sys.argv[2]).read_bytes()
        # Locate the embedded ZIP by its end record, independent of the PE section layout.
        end = data.find(b'PK\x05\x06')
        with zipfile.ZipFile(archive) as source:
            expected = {name for name in source.namelist() if not name.endswith('/') and (
                name in {'WinMerge/WinMergeU.exe', 'WinMerge/COPYING', 'WinMerge/Contributors.txt',
                         'WinMerge/ReadMe.txt', 'WinMerge/Resources/splash.png'} or
                name.count('/') == 2 and name.startswith(('WinMerge/Languages/', 'WinMerge/Filters/', 'WinMerge/ColorSchemes/')))}
            while 0 <= end <= len(data) - 22:
                count, size, offset, comment = struct.unpack_from('<HIIH', data, end + 10)
                start = end - size - offset
                if count == len(expected) == 66 and start >= 0 and not comment and data.startswith(b'PK\x03\x04', start):
                    with zipfile.ZipFile(io.BytesIO(data[start:end+22])) as embedded:
                        if (len(embedded.namelist()) == count and set(embedded.namelist()) == expected
                                and all(embedded.read(n) == source.read(n) for n in expected)):
                            print('Verified all 66 embedded WinMerge files against the pinned x64 release')
                            break
                end = data.find(b'PK\x05\x06', end + 4)
            else:
                raise SystemExit('Missing verified WinMerge payload. Do not sign or publish this build.')
    elif len(sys.argv) == 2 and not sys.argv[1].startswith('--'):
        prepare('full-src.7z', pathlib.Path(sys.argv[1]).resolve())
    else:
        raise SystemExit('Expected no arguments, a release directory or --verify-payload EXE')
