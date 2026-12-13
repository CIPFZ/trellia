"""纹理预算检查的回归用例，运行 python3 -B scripts/test_texture_budget.py。"""

import struct
import tempfile
import unittest
import zlib
from pathlib import Path

from check_texture_budget import inspect_textures


class TextureBudgetTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)

    def header(self, name, width, height):
        # 只提供 IHDR，确保检查不需要解码整张图。
        data = b'IHDR' + struct.pack('>IIBBBBB', width, height, 8, 6, 0, 0, 0)
        path = self.root / name
        path.parent.mkdir(exist_ok=True)
        path.write_bytes(b'\x89PNG\r\n\x1a\n\0\0\0\r' + data + struct.pack('>I', zlib.crc32(data)))
        return path

    def test_limit_and_unique_paths(self):
        path = self.header('skin/a.png', 4096, 2768)
        sizes, oversized = inspect_textures([self.root, path], 4096)
        self.assertEqual(list(sizes.values()), [(4096, 2768)])
        self.assertEqual(oversized, [])

    def test_both_dimensions(self):
        a = self.header('a.png', 2049, 128)
        b = self.header('b.png', 128, 2049)
        self.header('c.png', 2048, 2048)
        _, oversized = inspect_textures([self.root], 2048)
        self.assertEqual(oversized, [a.resolve(), b.resolve()])

    def test_bad_header(self):
        path = self.header('a.png', 1, 1)
        path.write_bytes(path.read_bytes()[:-1])
        with self.assertRaisesRegex(ValueError, 'a.png'):
            inspect_textures([self.root], 4096)

    def test_empty_or_missing(self):
        for path in [self.root, self.root / 'missing']:
            with self.assertRaises(ValueError):
                inspect_textures([path], 4096)


if __name__ == '__main__':
    unittest.main()
