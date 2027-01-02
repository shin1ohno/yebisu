"""Dialogs the ordinary sessions rarely reach: options with previews, folder trust, the list without numbers.

Usage: extra_specs.py OUT.jsonl VERSION...
"""

import sys

from build import NO, YES, Repo, ask, bash, call, hook_no, picks, plan, save, session, text

O = Repo("orders-api")
SCHEMAS = [
    (
        "1 つの表",
        "返金を orders の列に足す",
        "```sql\nALTER TABLE orders\n  ADD COLUMN refunded integer NOT NULL DEFAULT 0;\n```",
    ),
    (
        "返金の表",
        "返金ごとに 1 行。理由も残せる",
        "```sql\nCREATE TABLE refunds (\n  id bigserial PRIMARY KEY,\n  order_id text NOT NULL REFERENCES orders,\n  amount integer NOT NULL CHECK (amount > 0),\n  reason text NOT NULL DEFAULT ''\n);\n```",
    ),
    (
        "イベントの表",
        "注文の動きをすべて残す",
        "```sql\nCREATE TABLE order_events (\n  order_id text NOT NULL,\n  at timestamptz NOT NULL DEFAULT now(),\n  kind text NOT NULL,\n  body jsonb NOT NULL\n);\n```",
    ),
]
LAYOUTS = [
    (
        "List",
        "One column, works on a phone",
        "+----------------+\n| Tea      ¥1,200 |\n| Pot      ¥5,500 |\n+----------------+",
    ),
    (
        "Cards",
        "Two columns from 640 px",
        "+-------+ +-------+\n| Tea   | | Pot   |\n| 1,200 | | 5,500 |\n+-------+ +-------+",
    ),
]
PLAN = "# 返金の記録を残す\n\n1. `003_refunds.sql` を足す\n2. `store.refund` で 1 行ずつ書く\n3. 古い注文の返金額を移す\n4. `make test`\n"


def shown(question, header, options):
    return ask(
        {
            "question": question,
            "header": header,
            "multiSelect": False,
            "options": [{"label": a, "description": b, "preview": c} for a, b, c in options],
        },
        answer=picks([1]),
    )


def main():
    out = []
    for n, version in enumerate(sys.argv[2:]):
        v = tuple(int(x) for x in version.split("."))
        size = [(100, 40), (120, 50), (160, 50), (80, 30)][n % 4]
        if v >= (2, 0, 22):
            out.append(
                session(
                    f"extra-{version}-preview",
                    "claude",
                    version,
                    "orders-api",
                    "返金の履歴を残せるようにして",
                    [
                        [text("表の作り方を 3 つ考えました。")]
                        + [shown("返金はどの形で残しますか？", "表の形", SCHEMAS)],
                        [shown("Which layout should the refund list use?", "Layout", LAYOUTS)],
                    ],
                    *size,
                    hooks="pr",
                    tags=["preview"],
                    scenario="preview",
                )
            )
        out.append(
            session(
                f"extra-{version}-trust",
                "claude",
                version,
                "orders-api",
                "試験を流して",
                [[bash("make test", "試験を流す", YES)]],
                *size,
                hooks="pr" if v >= (2, 0, 45) else "none",
                untrusted=True,
                tags=["trust"],
                scenario="folder trust",
            )
        )
        if v >= (2, 0, 60):
            out.append(
                session(
                    f"extra-{version}-plan-refused",
                    "claude",
                    version,
                    "orders-api",
                    "返金の記録を計画して",
                    [
                        [call("EnterPlanMode", {}, YES)],
                        *plan(version, PLAN, hook_no("先に件数を調べて")),
                        [
                            text("件数を数えます。"),
                            bash(
                                "psql \"$DATABASE_URL\" -c 'SELECT count(*) FROM orders WHERE refunded > 0'",
                                "返金のある注文を数える",
                                YES,
                            ),
                        ],
                        [bash("make test N=2", "試験を流す", NO)],
                    ],
                    *size,
                    hooks="pr",
                    tags=["plan refused"],
                    scenario="plan refused",
                )
            )
    save(sys.argv[1], out)
    print(len(out), "sessions")


if __name__ == "__main__":
    main()
