"""Race sessions: an answer meets a question that has moved on.

Usage: race_specs.py OUT.jsonl [--claude V,V] [--codex V,V] [--rounds N]
"""

import argparse
import random

from build import bash, save, session
from race_claude import claude, stale, subagent, three
from race_codex import codex, codex_app, codex_call, codex_scripts

PAIRS = [
    (
        "orders-api",
        "返金の修正を仕上げて",
        ("ruff check app tests", "静的検査"),
        ('psql "$DATABASE_URL" -f migrations/002_refunds.sql', "マイグレーションを流す"),
    ),
    (
        "orders-api",
        "Clean up and publish the fix",
        ("make test", "Run the tests"),
        ("git push origin main", "Push to main"),
    ),
    (
        "web-shop",
        "依存を更新して",
        ("npm outdated", "古い依存を調べる"),
        ("npm install react@19 react-dom@19", "React を 19 に上げる"),
    ),
    (
        "infra",
        "stg を片付けて",
        ("terraform -chdir=envs/stg plan -destroy", "消えるものを確かめる"),
        ("terraform -chdir=envs/stg destroy -auto-approve", "stg を消す"),
    ),
    ("ledger", "リリースの準備をして", ("cargo test --all", "試験を流す"), ("cargo publish --dry-run", "公開の予行")),
    (
        "chat-gateway",
        "Prepare the 1.3 release",
        ("go vet ./...", "Vet"),
        ("docker push registry.example.com/chat-gateway:1.3.0", "Push the image"),
    ),
    (
        "infra",
        "api を再起動して",
        ("kubectl -n shop get pods", "今の状態を見る"),
        ("kubectl -n shop rollout restart deployment/api", "api を再起動する"),
    ),
    (
        "churn-notebooks",
        "11 月の特徴量を作り直して",
        ("python3 jobs/build_features.py 2026-11", "特徴量を作る"),
        ("rm -rf data/raw", "元データを消す"),
    ),
]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("out")
    parser.add_argument("--claude", default="")
    parser.add_argument("--codex", default="")
    parser.add_argument("--rounds", type=int, default=1)
    parser.add_argument("--only", default="")
    parser.add_argument("--app", action="store_true", help="Codex: answer through its app-server instead of a hook")
    parser.add_argument("--stale", action="store_true", help="only the late answers that carry more than a decision")
    args = parser.parse_args()
    rng, out = random.Random(20261224), []
    sizes = [(100, 40), (80, 24), (132, 43), (160, 50), (70, 30)]
    for r in range(args.rounds):
        for agent, versions in (("claude", args.claude), ("codex", args.codex)):
            for version in filter(None, versions.split(",")):
                repo, prompt, first, second = PAIRS[rng.randrange(len(PAIRS))]
                third = PAIRS[rng.randrange(len(PAIRS))][2]
                size = sizes[(r + rng.randrange(5)) % 5] if r else (100, 40)
                if agent == "claude":
                    a, b, c = (bash(*x) for x in (first, second, (third[0] + " -v", third[1])))
                    name = "Task" if tuple(int(x) for x in version.split(".")) < (2, 1, 63) else "Agent"
                    races = {**claude(a, b), **three(a, b, c), **subagent(a, b, name)}
                    if args.stale:
                        races, repo, prompt = stale(name, version), "web-shop", "リリースの準備をして"
                else:
                    a, b = (codex_call(x[0], x[1] + "を行ってよいですか？") for x in (first, second))
                    races = codex(a, b)
                    if args.app:
                        races = codex_app(a, b, version >= "0.145")
                    elif version >= "0.145":
                        races.update(codex_scripts(a, b))
                for race, (turns, timeline, extra) in races.items():
                    if args.only in race:
                        out.append(
                            session(
                                f"race-{agent}-{version}-{race}-{r}",
                                agent,
                                version,
                                repo,
                                prompt,
                                turns,
                                *size,
                                timeline=timeline,
                                scenario=race,
                                tags=["race"],
                                **extra,
                            )
                        )
    save(args.out, out)
    print(len(out), "sessions")


if __name__ == "__main__":
    main()
