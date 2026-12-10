import importlib.util
import pathlib
import unittest

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[2]
spec = importlib.util.spec_from_file_location("lx_lsp", HERE / "lx-lsp.py")
lx = importlib.util.module_from_spec(spec)
spec.loader.exec_module(lx)


class LxLspTest(unittest.TestCase):
    def setUp(self):
        lx.current_uri = "file:///test.lx"

    def test_definition_of_function(self):
        text = (ROOT / "examples" / "hello.lx").read_text()
        # `add` in `println(add(2, 3))`
        decl = lx.find_definition(text, 7, 12)
        self.assertIsNotNone(decl)
        self.assertEqual(decl[0], "add")
        self.assertEqual(decl[1], 0)

    def test_references(self):
        text = (ROOT / "examples" / "generic_methods.lx").read_text()
        refs = lx.find_references(text, 2, 7)
        self.assertGreaterEqual(len(refs), 4)
        self.assertEqual(refs[0]["range"]["start"]["line"], 2)

    def test_symbols_are_hierarchical(self):
        text = (ROOT / "examples" / "generic_methods.lx").read_text()
        symbols = lx.document_symbols(text)
        pair = next(s for s in symbols if s["name"] == "Pair" and s["kind"] == 23)
        self.assertEqual([c["name"] for c in pair["children"]], ["a", "b"])
        impl = next(s for s in symbols if s["name"].startswith("Pair<T>"))
        self.assertIn("first", [c["name"] for c in impl["children"]])


if __name__ == "__main__":
    unittest.main()
