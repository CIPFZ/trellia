#!/usr/bin/env python3
"""离线检查指定 PNG 或目录的纹理尺寸，估算同时解码为 RGBA8 的像素量。

只读取 PNG 文件头，不验证完整图像、探测设备或测量实际显存。
返回码 0 表示通过，1 表示超过指定上限，2 表示参数或输入有误。
"""

import argparse
import struct
import zlib
from pathlib import Path


def png_size(path):
    with path.open('rb') as stream:
        header = stream.read(33)
    if (len(header) != 33 or header[:16] != b'\x89PNG\r\n\x1a\n\0\0\0\rIHDR'
            or zlib.crc32(header[12:29]) != int.from_bytes(header[29:], 'big')):
        raise ValueError(f'{path} 的 PNG 文件头无效')
    width, height = struct.unpack('>II', header[16:24])
    if not (0 < width < 2**31 and 0 < height < 2**31):
        raise ValueError(f'{path} 的图像尺寸无效')
    return width, height


def inspect_textures(inputs, max_side):
    if max_side <= 0:
        raise ValueError('纹理边长上限须为正整数')
    files = set()
    for path in inputs:
        candidates = path.rglob('*') if path.is_dir() else [path]
        images = {p.resolve() for p in candidates if p.suffix.lower() == '.png' and p.is_file()}
        if not images:
            raise ValueError(f'{path} 未找到 PNG 文件')
        files.update(images)
    sizes = {p: png_size(p) for p in sorted(files)}
    return sizes, [p for p, size in sizes.items() if max(size) > max_side]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('inputs', type=Path, nargs='+', help='PNG 文件或目录，可指定多个')
    parser.add_argument('--max-side', type=int, required=True, help='模拟的单边上限（像素）')
    args = parser.parse_args()
    try:
        sizes, oversized = inspect_textures(args.inputs, args.max_side)
    except (OSError, ValueError) as error:
        parser.error(str(error))
    total = 0
    for path, (width, height) in sizes.items():
        size = width * height * 4
        total += size
        status = '超限' if path in oversized else '通过'
        print(f'{status} {width:5} × {height:<5} {size / 2**20:8.3f} MiB  {path}')
    print(f'单边上限 {args.max_side} px，{len(sizes)} 张图中 {len(oversized)} 张超限，'
          f'RGBA8 像素合计 {total / 2**20:.3f} MiB')
    return int(bool(oversized))


if __name__ == '__main__':
    raise SystemExit(main())
