"""Export one month of orders as CSV for accounting. Usage: export_orders.py 2026-11"""

import csv
import sys

from app.store import _connect

month = sys.argv[1]
with _connect() as db:
    rows = db.execute("SELECT id, email, total, refunded FROM orders WHERE to_char(created_at, 'YYYY-MM') = %s", (month,))
    out = csv.writer(sys.stdout)
    out.writerow(["id", "email", "total", "refunded"])
    out.writerows(rows)
