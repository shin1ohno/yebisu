from fastapi import FastAPI, HTTPException

from app import mailer, pricing, store
from app.models import Order, Refund

app = FastAPI(title="orders-api")


@app.get("/health")
def health() -> dict[str, str]:
    return {"status": "ok"}


@app.post("/orders")
def create_order(order: Order) -> dict[str, int | str]:
    total = pricing.total(order)
    order_id = store.save(order, total)
    mailer.send_receipt(order.email, order_id, total)
    return {"id": order_id, "total": total}


@app.get("/orders/{order_id}")
def get_order(order_id: str) -> dict:
    row = store.find(order_id)
    if row is None:
        raise HTTPException(404, "order not found")
    return row


@app.post("/orders/{order_id}/refund")
def refund(order_id: str, body: Refund) -> dict[str, int]:
    row = store.find(order_id)
    if row is None:
        raise HTTPException(404, "order not found")
    amount = pricing.refundable(row, body.lines)
    store.refund(order_id, amount)
    return {"refunded": amount}
