import json
import tempfile
import unittest
from pathlib import Path

import torch

from train import INPUTS, Network, load, mirror_files


class TrainingTests(unittest.TestCase):
    def test_mirror_squares_and_crowns(self):
        x = torch.tensor([0, 1279, 1280, 1343, 1344, 1471, 1472, 1477, INPUTS])
        expected = [7, 1272, 1280, 1343, 1351, 1464, 1472, 1477, INPUTS]
        self.assertEqual(mirror_files(x).tolist(), expected)
        self.assertTrue(torch.equal(x, mirror_files(mirror_files(x))))

    def test_split_and_sign(self):
        rows = [[True, 100, 2, 20, [10], [5]], [False, -50, 3, -10, [5], [10]]]
        game = dict(score=1, reason="limit", rows=rows)
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "games.jsonl"
            path.write_text("".join(json.dumps(dict(game, seed=i)) + "\n" for i in [5, 1]))
            x, (valid, result, score, _, _, limit) = load(path)
            self.assertEqual(valid.tolist(), [0, 0, 1, 1])
            self.assertEqual(result.tolist(), [1, 0, 1, 0])
            self.assertEqual(score.tolist(), [100, -50, 100, -50])
            self.assertTrue(limit.all())
            self.assertTrue((x[:, :, 1:] == INPUTS).all())
            path.write_text(path.read_text() * 2)
            with self.assertRaises(ValueError):
                load(path)

    @unittest.skipUnless(torch.cuda.is_available(), "GPU required")
    def test_gpu_matches_cpu_and_exports_the_same_weights(self):
        model = Network()
        x = torch.tensor([[[7, 1280, INPUTS], [1264, 1312, INPUTS]]], dtype=torch.int32)
        expected = model(x).detach()
        with tempfile.TemporaryDirectory() as tmp:
            cpu = Path(tmp) / "cpu.nnue"
            gpu = Path(tmp) / "gpu.nnue"
            model.export(cpu, 2804.173)
            model.to("cuda")
            torch.testing.assert_close(model(x.to("cuda")).cpu(), expected)
            model.export(gpu, 2804.173)
            self.assertEqual(cpu.read_bytes(), gpu.read_bytes())

    def test_padding_does_not_affect_score(self):
        model = Network()
        x = torch.tensor([[[7, 1280], [1264, 1312]]])
        padded = torch.nn.functional.pad(x, (0, 4), value=INPUTS)
        torch.testing.assert_close(model(x), model(padded))


if __name__ == "__main__":
    unittest.main()
