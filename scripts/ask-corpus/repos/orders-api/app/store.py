import json
import os
import uuid

import psycopg

from app.models import Order

DATABASE_URL = os.environ.get("DATABASE_URL", "postgresql://localhost/orders_dev")


def _connect() -> psycopg.Connection:
    return psycopg.connect(DATABASE_URL, autocommit=True)


def save(order: Order, total: int) -> str:
    order_id = uuid.uuid4().hex[:12]
    with _connect() as db:
        db.execute(
            "INSERT INTO orders (id, email, lines, coupon, total) VALUES (%s, %s, %s, %s, %s)",
            (order_id, order.email, json.dumps([line.model_dump() for line in order.lines]), order.coupon, total),
        )
    return order_id


def find(order_id: str) -> dict | None:
    with _connect() as db:
        row = db.execute("SELECT id, lines, total, tax_included FROM orders WHERE id = %s", (order_id,)).fetchone()
    if row is None:
        return None
    return {"id": row[0], "lines": row[1], "total": row[2], "tax_included": row[3]}


def refund(order_id: str, amount: int) -> None:
    with _connect() as db:
        db.execute("UPDATE orders SET refunded = refunded + %s WHERE id = %s", (amount, order_id))
