"""Exercise the study controls with scripted choices, never reader data."""
from contextlib import redirect_stdout
from io import StringIO
from unittest import TestCase
from unittest.mock import patch

from trial import candidates, inspect, trial, TASKS


class ReaderControlsTest(TestCase):
    def setUp(self):
        self.result = {
            "source": [{"name":"end_headers","path":"server.py","line":10},
                       {"name":"flush_headers","path":"server.py","line":20}],
            "reference": ["Reply", "Reply"],
            "proposals": {"names": [0, 0]},
            "evidence": {"names": [(0, 1, "candidate + name headers")]},
        }

    def test_label_swaps_preserve_membership_and_explain_why_members_are_linked(self):
        words = candidates(self.result, "names", "word")
        named = candidates(self.result, "names", "sample")
        self.assertEqual(words[0][2], named[0][2])
        self.assertNotEqual(words[0][1], named[0][1])
        output = StringIO()
        with redirect_stdout(output), patch("builtins.input", return_value="n"):
            self.assertEqual(inspect(self.result,"names",named), [{"group":1,"accepted":False}])
        self.assertIn("candidate + name headers",output.getvalue())
        self.assertIn("line 20",output.getvalue())

    def test_trial_scores_only_first_choices(self):
        guesses = ["1", ""] + ["1"] * (len(TASKS)-2)
        with redirect_stdout(StringIO()), patch("builtins.input", side_effect=guesses):
            result = trial([(1, "Sample", list(range(45)))], 4)
        self.assertEqual(len(result),len(TASKS))
        self.assertEqual(sum(a["correct"] for a in result), len(TASKS)-1)
        self.assertIsNone(result[1]["choice"])
