# 障害のとき

1. 状態のページを確かめる
2. `kubectl -n shop get pods`
3. 直前の反映を戻す: `kubectl -n shop rollout undo deployment/api`
4. #ops に、時刻と影響を書く

worker は 2 台にしないこと。
