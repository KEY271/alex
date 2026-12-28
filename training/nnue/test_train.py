import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import torch

from subsample import subsample
from train import INPUTS, Network, load, mirror_files


class TrainingTests(unittest.TestCase):
    def test_subsample_preserves_split_and_ignores_input_order(self):
        games = [json.dumps(dict(seed=i, rows=list(range(8)))) + "\n" for i in (1, 5, 6)]
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp) / "rows"
            first = Path(tmp) / "first"
            second = Path(tmp) / "second"
            source.write_text("".join(games))
            subsample(source, first, 9, 3, 42)
            source.write_text("".join(reversed(games)))
            subsample(source, second, 9, 3, 42)
            self.assertEqual(first.read_bytes(), second.read_bytes())
            rows = {g["seed"]: g["rows"] for g in map(json.loads, first.read_text().splitlines())}
            self.assertEqual(len(rows[1]) + len(rows[6]), 9)
            self.assertEqual(len(rows[5]), 3)
            for values in rows.values():
                self.assertEqual(values, sorted(set(values)))
            with self.assertRaises(ValueError):
                subsample(source, Path(tmp) / "too_many", 17, 3, 42)

    def test_epoch_exports_include_the_selected_model_and_references(self):
        row = [True, 100, 2, 20, [10], [5]]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            data = root / "data.jsonl"
            data.write_text("".join(
                json.dumps(dict(score=1, reason="no_moves", seed=i, rows=[row])) + "\n"
                for i in (1, 5)
            ))
            checkpoints = root / "checkpoints"
            output = root / "best.nnue"
            reference = root / "best.ref"
            result = subprocess.run([
                sys.executable, str(Path(__file__).with_name("train.py")), str(data), str(output),
                "--epochs", "2", "--checkpoint-dir", str(checkpoints), "--check", str(reference),
            ], check=True, stdout=subprocess.PIPE, text=True)
            self.assertEqual(sorted(p.name for p in checkpoints.iterdir()),
                             ["epoch-01.nnue", "epoch-01.ref", "epoch-02.nnue", "epoch-02.ref"])
            selected = int(result.stdout.split("Selected epoch ")[1].split(",")[0])
            for path in (output, reference):
                snapshot = checkpoints / f"epoch-{selected:02}{path.suffix}"
                self.assertEqual(path.read_bytes(), snapshot.read_bytes())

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
