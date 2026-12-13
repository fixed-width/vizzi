"""Small checks on the experiment's metrics, independent of the held-out sample."""
import unittest

from partitions import cluster, compare, corrections, instability


class GroupingTest(unittest.TestCase):
    def test_correcting_a_split_costs_moves_even_when_both_fragments_are_pure(self):
        self.assertEqual(corrections(["a","a","b","b"], [0,1,2,2]), 1)
        self.assertEqual(corrections(["a","a","b","b"], [1,1,1,1]), 2)
        self.assertEqual(corrections(["a","a","b","b"], [8,8,2,2]), 0)
        self.assertEqual(corrections(["a","a","b","a","a"], [1,1,1,2,2]), 2)

    def test_labels_are_irrelevant_to_pair_scores(self):
        self.assertEqual(instability([0,1,1],[2,4,4]),0)
        self.assertEqual(instability([0,1,1],[2,2,4]),2)
        self.assertEqual(compare(["a","a","b"],[1,1,1]),dict(groups=1,moves=1,true_pairs=1,false_pairs=2,missed_pairs=0))

    def test_only_written_calls_can_supply_grouping_evidence(self):
        members=[("fetch_user","get person"),("load_user","query database"),("load_item","select item"),("load_user","query database")]
        links=[(0,1,"candidate"),(1,2,"candidate"),(0,3,"import")]
        self.assertEqual(cluster(members,links,"calls")[0],[0,0,0,3])
        self.assertEqual(cluster(members,links,"text")[0],[0,1,2,3])
        grouped,reasons=cluster(members,links,"names")
        self.assertEqual(grouped,[0,0,0,3])
        self.assertEqual(len(reasons),2)
        self.assertIn("user",reasons[0][-1])
        self.assertEqual(cluster(members,[(0,2,"bound")],"names")[0],[0,1,0,3])
