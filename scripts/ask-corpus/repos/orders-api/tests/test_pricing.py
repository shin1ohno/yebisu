from app.models import Line, Order
from app.pricing import discount, total


def order(**kw):
    return Order(email="a@example.com", lines=[Line(sku="TEA-1", quantity=2, unit_price=1200)], **kw)


def test_total_adds_tax_and_shipping():
    assert total(order()) == 2400 + 240 + 550


def test_coupon():
    assert discount(order(coupon="WELCOME10")) == 240


def test_free_shipping():
    big = Order(email="a@example.com", lines=[Line(sku="POT-3", quantity=1, unit_price=5000)])
    assert total(big) == 5500
