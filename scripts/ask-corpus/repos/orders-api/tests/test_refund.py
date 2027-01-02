"""Refunds for old and new orders. The old ones come from a real export with names removed."""

import json
from pathlib import Path

import pytest

from app.pricing import refundable

FIXTURES = Path(__file__).parent / "fixtures"
LEGACY = json.loads((FIXTURES / "orders_legacy.json").read_text())


@pytest.mark.parametrize("row", LEGACY, ids=lambda r: r["id"])
def test_legacy_refund_keeps_tax_inside(row):
    assert refundable(row, list(range(len(row["lines"])))) == row["paid"]


def test_new_refund_adds_tax():
    row = {"lines": [{"quantity": 1, "unit_price": 1000}]}
    assert refundable(row, [0]) == 1100
