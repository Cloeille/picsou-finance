import unittest

import virtual_pad as vp


def keypad():
    cells = [""] * 16
    for index, digit in enumerate(vp.REFERENCES):
        cells[index] = vp.REFERENCES[digit]
    return cells


class Keypad(unittest.TestCase):
    def test_reads_every_digit(self):
        self.assertEqual(sorted(vp.read_layout(keypad())), list("0123456789"))

    def test_refuses_a_missing_repeated_or_unknown_key(self):
        missing, repeated, unknown = keypad(), keypad(), keypad()
        missing[0] = ""
        repeated[12] = repeated[0]
        unknown[0] = "1" * 144
        for cells in (missing, repeated, unknown, keypad()[:9]):
            with self.assertRaises(vp.KeypadError):
                vp.read_layout(cells)


if __name__ == "__main__":
    unittest.main()
