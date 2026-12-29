import json
import math
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace

from arena import match
from fit import validate, Network
from inspect_data import check_mixed, inspect


class Stage6Tests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.path = self.root / "test.jsonl"

    def write(self, records):
        self.path.write_text("".join(json.dumps(r) + "\n" for r in records))

    def test_count_games_across_views_and_exclude_validation(self):
        def game(seed, sq):
            row = [True, 0, 1, 0, [sq, 1344 + sq], [sq, 1344 + sq]]
            return dict(seed=seed, rows=[row] * 12)

        self.write([game(i, 0) for i in range(1, 13) if i % 5] +
                   [game(5, 32), game(13, 33)])
        result = inspect([self.path])
        self.assertEqual(result["games"]["advanced"], 1)
        self.assertEqual(result["observed_buckets"], 2)
        self.assertEqual(result["rare_buckets"], 1)
        self.assertEqual(result["observed_relative"], 1)
        self.assertEqual(result["rare_relative"], 0)
        with self.assertRaisesRegex(ValueError, "Duplicate"):
            inspect([self.path, self.path])

    def test_mixed_starting_positions_are_rejected(self):
        self.write([dict(seed=1, rows=[]), dict(seed=2, rows=[], startpos="two-arrow")])
        with self.assertRaisesRegex(ValueError, "Mixed starting positions"):
            inspect([self.path])

    def test_fast_labels_allow_depth_one_but_reject_mixed_budgets(self):
        game = dict(seed=1, nodes=2000, startpos="cngkpgnc/llhhhhll/8/8/8/8/LLHHHHLL/CNGPKGNC b - 0 0",
                    rows=[[True, 0, 1, 0, [0, 1344], [0, 1344]]])
        self.write([game])
        self.assertEqual(inspect([self.path], fast=True)["positions"]["train"], 1)
        for change in (dict(nodes=5000), dict(retry_nodes=20000), dict(startpos=None)):
            self.write([game | change])
            with self.assertRaisesRegex(ValueError, "Invalid fast labels"):
                inspect([self.path], fast=True)

    def test_mixed_labels_require_retries_for_shallow_scores(self):
        game = dict(seed=1, nodes=5000, retry_nodes=20000, retries=1, deep_rows=[0],
                    startpos="cngkpgnc/llhhhhll/8/8/8/8/LLHHHHLL/CNGPKGNC b - 0 0",
                    rows=[[True, 0, 1], [False, 0, 2]])
        check_mixed(game)
        for change in (dict(deep_rows=[1]), dict(retries=0), dict(nodes=20000),
                       dict(startpos=None), dict(deep_rows=[2])):
            with self.assertRaises(ValueError):
                check_mixed(game | change)

    def test_validation_compares_static_on_known_results_only(self):
        self.write([dict(seed=i, reason=reason, score=1,
                         rows=[[True, 0, 1, static, [0], [1]]])
                    for i, reason, static in [(1, "no_moves", 0), (5, "limit", 0),
                                              (10, "no_moves", 2804.173)]])
        args = SimpleNamespace(arch="legacy", device="cpu")
        net = Network()
        result = validate(net, [self.path], args)
        self.assertEqual(result, validate(net, [self.path], args))
        self.write([dict(seed=5, reason="limit", score=1, rows=[[True, 0, 1, 0, [0], [1]]])])
        with self.assertRaisesRegex(ValueError, "Invalid validation"):
            validate(net, [self.path], args)
        self.assertEqual((result["validation"], result["known"]), (2, 1))
        self.assertAlmostEqual(result["teacher_static_outcome_ce"], math.log1p(math.exp(-1)))

    def test_pair_test_treats_two_colors_as_one_opening(self):
        games = [dict(seed=i, candidate=c, nodes=5000, moves=[i] * 8,
                      black_score=int(c == "b")) for i in range(3) for c in "bw"]
        self.write(games)
        args = SimpleNamespace(out=self.root, nodes=5000)
        result = match(args, "test", "a", "b", 3, 0)
        self.assertEqual(result["wdl"], [6, 0, 0])
        self.assertEqual(result["paired_p"], 0.25)
        games[0]["moves"][0] = 99
        self.write(games)
        with self.assertRaisesRegex(ValueError, "Opening mismatch"):
            match(args, "test", "a", "b", 3, 0)
