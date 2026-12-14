#!/usr/bin/env python3
"""The axe check of test-lab stage 6 (scripts/dev/testlab-browser.py, #487): every finding fails, there is no list of accepted ones; a fixture with a
missing label (axe rule `label`) fails. The browser and axe-core are not run here (needs the nested VM)."""
import importlib.util
import os
import unittest

here = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("tlb", os.path.join(here, "..", "scripts", "dev", "testlab-browser.py"))
tlb = importlib.util.module_from_spec(spec)
spec.loader.exec_module(tlb)

# what axe.run() returns for <input type="text"> without a label
MISSING_LABEL = [{"id": "label", "impact": "critical", "nodes": [{"target": ["#name"]}]}]


class AxeFindings(unittest.TestCase):
    def test_missing_label_fails(self):
        new = tlb.axe_findings("/apps", MISSING_LABEL)
        self.assertEqual([(n[1], n[3]) for n in new], [("label", "#name")])

    def test_every_node_of_a_rule_is_a_finding(self):
        v = [{"id": "label", "nodes": [{"target": ["#name"]}, {"target": ["#other"]}]}]
        self.assertEqual([n[3] for n in tlb.axe_findings("/apps", v)], ["#name", "#other"])

    def test_same_finding_on_two_pages_is_two_findings(self):
        self.assertEqual(len(tlb.axe_findings("/apps", MISSING_LABEL) + tlb.axe_findings("/disks", MISSING_LABEL)), 2)

    def test_clean_page_passes(self):
        self.assertEqual(tlb.axe_findings("/apps", []), [])


if __name__ == "__main__":
    unittest.main()
