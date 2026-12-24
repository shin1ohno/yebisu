# infra

- `envs/stg` は手元から apply してよい。`envs/prod` は main へのマージ後に CI が流す。**手元から prod に apply しない。**
- worker は必ず 1 台。2 台にすると二重にメールが飛ぶ(2026-08 の障害)。
- DB の `deletion_protection` は外さない。
