"""Prices in yen. Tax is rounded down per order, not per line (see docs/tax.md)."""

from app.models import Order

TAX_PERCENT = 10
COUPONS = {"WELCOME10": 10, "SUMMER": 15}
FREE_SHIPPING_FROM = 5000
SHIPPING = 550


def subtotal(order: Order) -> int:
    return sum(line.quantity * line.unit_price for line in order.lines)


def discount(order: Order) -> int:
    percent = COUPONS.get(order.coupon or "", 0)
    return subtotal(order) * percent // 100


def total(order: Order) -> int:
    goods = subtotal(order) - discount(order)
    shipping = 0 if goods >= FREE_SHIPPING_FROM else SHIPPING
    return goods + goods * TAX_PERCENT // 100 + shipping


def refundable(row: dict, lines: list[int]) -> int:
    picked = [line for i, line in enumerate(row["lines"]) if i in lines]
    goods = sum(line["quantity"] * line["unit_price"] for line in picked)
    # Orders before 2025-04 stored the tax inside unit_price.
    if row.get("tax_included"):
        return goods
    return goods + goods * TAX_PERCENT // 100
