import os

import httpx

API = os.environ.get("MAIL_API", "http://localhost:8025/api/send")


def send_receipt(to: str, order_id: str, total: int) -> None:
    body = {"to": to, "subject": f"ご注文 {order_id} を受け付けました", "text": f"合計 {total:,} 円"}
    httpx.post(API, json=body, timeout=5)
