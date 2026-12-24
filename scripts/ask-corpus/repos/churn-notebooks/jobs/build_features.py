"""Build monthly features from raw usage logs."""

import argparse
from pathlib import Path

import pandas as pd


def build(raw: pd.DataFrame, month: str) -> pd.DataFrame:
    window = raw[raw["date"].dt.strftime("%Y-%m") == month]
    grouped = window.groupby("user_id")
    out = grouped.agg(logins=("event", lambda e: (e == "login").sum()), orders=("event", lambda e: (e == "order").sum()))
    last = raw.groupby("user_id")["date"].max()
    out["days_since_last"] = (pd.Timestamp(month) + pd.offsets.MonthEnd(1) - last).dt.days
    return out.fillna(0).reset_index()


if __name__ == "__main__":
    args = argparse.ArgumentParser()
    args.add_argument("month")
    args.add_argument("--raw", type=Path, default=Path("data/raw"))
    a = args.parse_args()
    frame = pd.concat(pd.read_parquet(p) for p in sorted(a.raw.glob("*.parquet")))
    build(frame, a.month).to_parquet(f"data/features_{a.month}.parquet")
