import copy
import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location("offline_doc_check", Path(__file__).with_name("offline-doc-check.py"))
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


def state(host="qa-alpha", kind="Herdr2", offline=False, receipts=None):
    return {"peer": {"inputs": 0, "keys": [], "pastes": []}, "offline_doc": {
        "selected_host": host, "selected_kind": kind, "selected_document": module.IDS[1].split("\0")[1], "surface_terminal": "t30",
        "rows": {"spaces": [{"host": "qa-alpha", "id": ident, "name": name, "tabs": tabs, "detail": "Not connected" if offline else "No agent", "current": False} for ident, name, tabs in zip(module.IDS, ["Build", "beta"], [2, 1])]},
        "receipts": receipts if receipts is not None else [[], []],
    }}


class OfflineDocOracleTests(unittest.TestCase):
    def sample(self):
        before = state()
        away = state("qa-beta", "Herdr2", True)
        reopened = state()
        received = state(receipts=[[['t30', list(b'offline-doc-marker-herdr2')]], []])
        return [before, away, reopened, received]

    def test_rejects_missing_attachment(self):
        with self.assertRaises(ValueError): module.required_attachments({}, "herdr1")

    def test_accepts_receiving_marker(self):
        module.validate("herdr2", *self.sample())

    def test_rejects_missing_rows_and_wrong_destination(self):
        sample = self.sample()
        sample[1]["offline_doc"]["rows"]["spaces"].pop()
        with self.assertRaises(ValueError): module.validate("herdr2", *sample)
        sample = self.sample()
        sample[2]["offline_doc"]["surface_terminal"] = "t1"
        with self.assertRaises(ValueError): module.validate("herdr2", *sample)

    def test_rejects_duplicate_or_wrong_host_marker(self):
        sample = self.sample()
        sample[3]["offline_doc"]["receipts"][0] *= 2
        with self.assertRaises(ValueError): module.validate("herdr2", *sample)
        sample = self.sample()
        sample[3]["offline_doc"]["receipts"][1] = copy.deepcopy(sample[3]["offline_doc"]["receipts"][0])
        with self.assertRaises(ValueError): module.validate("herdr2", *sample)

    def herdr1_sample(self):
        sample = self.sample()
        sample[1]["offline_doc"]["selected_kind"] = "Herdr1"
        sample[3]["offline_doc"]["receipts"] = [[['t30', list(b'offline-doc-marker-herdr1')]], []]
        return sample

    def test_accepts_herdr1_peer_state(self):
        module.validate("herdr1", *self.herdr1_sample())

    def test_rejects_missing_peer_or_inputs(self):
        for index in (2, 3):
            for key in ("peer", "inputs", "keys", "pastes"):
                with self.subTest(index=index, missing=key):
                    sample = self.herdr1_sample()
                    if key == "peer":
                        del sample[index]["peer"]
                    else:
                        del sample[index]["peer"][key]
                    with self.assertRaises(ValueError): module.validate("herdr1", *sample)
            for key, value in (("peer", []), ("inputs", True), ("inputs", False),
                               ("inputs", []), ("keys", 0), ("pastes", 0)):
                with self.subTest(index=index, key=key, value=value):
                    sample = self.herdr1_sample()
                    if key == "peer":
                        sample[index]["peer"] = value
                    else:
                        sample[index]["peer"][key] = value
                    with self.assertRaises(ValueError): module.validate("herdr1", *sample)
        for key, value in (("inputs", 1), ("keys", ["key"]), ("pastes", ["paste"])):
            with self.subTest(changed=key):
                sample = self.herdr1_sample()
                sample[3]["peer"][key] = value
                with self.assertRaises(ValueError): module.validate("herdr1", *sample)

    def test_rejects_invalid_state_fields(self):
        for index, key, value in ((1, "selected_host", "wrong"), (1, "selected_kind", "Herdr1"), (2, "selected_document", "wrong")):
            sample = self.sample()
            sample[index]["offline_doc"][key] = value
            with self.assertRaises(ValueError): module.validate("herdr2", *sample)
        for key, value in (("detail", "No agent"), ("current", True)):
            sample = self.sample()
            sample[1]["offline_doc"]["rows"]["spaces"][0][key] = value
            with self.assertRaises(ValueError): module.validate("herdr2", *sample)


if __name__ == "__main__":
    unittest.main()
