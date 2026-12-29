import subprocess
import tempfile
import unittest
from pathlib import Path

import torch

from quantized import ACTIVE, IntegerNetwork, STAGES, activation, crown_features, pair, prepare
from train import mirror_files, write_reference


class IntegerTests(unittest.TestCase):
    def setUp(self):
        self.x = torch.full((2, 2, ACTIVE), 1478, dtype=torch.int32)
        view = torch.tensor([128, 194, 513, 409, 1344, 1472, 1475])
        self.x[0, :, :len(view)] = view
        self.x[1] = mirror_files(self.x[0])

    def test_bucket_boundaries_and_symmetry(self):
        x = crown_features(self.x)
        self.assertTrue(torch.equal(x[0], x[1]))
        self.assertEqual(x[0, 0, ACTIVE], 1478 + 128)
        self.assertEqual(x[0, 0, 2 * ACTIVE], 1478 + 8 * 1344 + 2 * 225 + 112)

    def test_rounding_and_gradient(self):
        x = torch.tensor([-1., 127., 128., 65280., 65281.], requires_grad=True)
        y = activation(x, 256)
        self.assertEqual(y.tolist(), [0., 0., 1., 255., 255.])
        y.sum().backward()
        self.assertEqual(x.grad[1], 1 / 256)
        self.assertEqual(pair(torch.tensor([127., 128., 1., 1.])).tolist(), [0., 1.])

    @unittest.skipUnless(Path("target/release/alex-trainer").exists(), "Build release trainer first")
    def test_export_all_stages(self):
        trainer = Path("target/release/alex-trainer")
        torch.manual_seed(42)
        with tempfile.TemporaryDirectory() as tmp:
            model = Path(tmp) / "model"
            ref = Path(tmp) / "ref"
            for stage in STAGES:
                with self.subTest(stage=stage):
                    x = self.x
                    if stage in ("royal", "threats"):
                        x = prepare(x, trainer, stage == "threats")
                    net = IntegerNetwork(stage)
                    net.export(model, 2804.173)
                    write_reference(ref, net, x, torch.arange(len(x)), 2804.173)
                    subprocess.run([trainer, "check", model, ref], check=True)


if __name__ == "__main__":
    unittest.main()
