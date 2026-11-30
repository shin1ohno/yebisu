"""Validate UIKit paint receipts and disposable Herdr peer input together."""
import math

STAGES = ("ready", "status-open", "query", "closed", "status-sentinel", "overflow-open",
          "overflow-query", "overflow-run", "overflow-sentinel", "menu-open", "menu-closed", "menu-sentinel", "fifo-fence")
SENTINELS = ("palette-status-sentinel", "palette-command-sentinel", "palette-menu-sentinel", "palette-fifo-fence")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def painted(state, host, style, require_selection=True):
    palette = state.get("palette")
    require(isinstance(palette, dict), "palette state missing")
    require(palette.get("open") is True and palette.get("host_kind") == host
            and palette.get("shortcut_style") == style, "wrong open host or shortcut style")
    session = palette.get("session")
    require(type(session) is int and session > 0 and palette.get("painted_session") == session,
            "missing or stale paint session")
    require(type(palette.get("painted_frame")) is int and palette["painted_frame"] > 0,
            "missing paint frame")
    require(palette.get("field_focused") is True, "palette field not focused")
    keys = ("panel_bounds", "field_bounds", "selected_bounds") if require_selection else ("panel_bounds", "field_bounds")
    for key in keys:
        rect = palette.get(key)
        require(isinstance(rect, list) and len(rect) == 4
                and all(type(value) in (int, float) and math.isfinite(value) for value in rect)
                and rect[2] > 0 and rect[3] > 0, f"invalid {key}")
    return palette


def peer_stream(host, records):
    by_target = {}
    if host == "herdr1":
        for record in records:
            input_message = record.get("ClientShellPaneInput")
            if not isinstance(input_message, dict):
                continue
            target = input_message.get("pane_id")
            require(isinstance(target, str) and target, "missing legacy input destination")
            for event in input_message.get("events", []):
                require(isinstance(event, dict) and set(event) == {"TextCommit"}
                        and isinstance(event["TextCommit"], str), "unexpected terminal key or paste")
                by_target[target] = by_target.get(target, "") + event["TextCommit"]
    elif host == "herdr2":
        for record in records:
            if "bytes" not in record:
                continue
            target, data = record.get("terminal"), record["bytes"]
            require(isinstance(target, str) and target and isinstance(data, list)
                    and all(type(byte) is int and 0 <= byte <= 255 for byte in data), "invalid core input")
            by_target[target] = by_target.get(target, b"") + bytes(data)
        by_target = {target: data.decode("utf-8", "replace") for target, data in by_target.items()}
    else:
        raise ValueError("unknown host")
    return by_target


def validate(host, events, records, style="ipad"):
    require(style in ("ipad", "herdr-prefix"), "unknown shortcut style")
    require([event.get("stage") for event in events] == list(STAGES), "UI stages missing or duplicated")
    states = {event["stage"]: event.get("state") for event in events}
    require(all(isinstance(state, dict) for state in states.values()), "missing qa.state")
    ready = states["ready"]
    require(ready.get("connected") is True and ready.get("screen") == "terminal", "peer not ready")
    first = painted(states["status-open"], host, style)
    query = painted(states["query"], host, style, require_selection=False)
    require(query["session"] == first["session"] and query.get("query") == "palette-query-only",
            "query not painted by opened session")
    require(states["query"].get("peer", {}).get("inputs") == states["status-open"].get("peer", {}).get("inputs"),
            "query emitted terminal input")
    overflow = painted(states["overflow-open"], host, style)
    searched = painted(states["overflow-query"], host, style)
    require(overflow["session"] != first["session"] and searched["session"] == overflow["session"]
            and searched.get("selected_id") == "toggle_sidebar", "overflow command not painted")
    run = states["overflow-run"].get("palette", {})
    require(run.get("last_activation") == "toggle_sidebar" and run.get("activation_count") == 1,
            "palette command was not executed exactly once")
    second = painted(states["menu-open"], host, style)
    require(second["session"] not in (first["session"], overflow["session"]), "native menu reused stale session")
    for stage in ("closed", "overflow-run", "overflow-sentinel", "menu-closed", "status-sentinel", "menu-sentinel", "fifo-fence"):
        require(states[stage].get("palette", {}).get("open") is False, f"{stage} left palette open")
    streams = peer_stream(host, records)
    require(not any(query in stream for stream in streams.values()
                    for query in ("palette-query-only", "Toggle Sidebar")), "query leaked to peer")
    matches = [(target, stream) for target, stream in streams.items() if SENTINELS[-1] in stream]
    require(len(matches) == 1, "FIFO fence missing or reached multiple destinations")
    target, stream = matches[0]
    for stage in ("status-sentinel", "overflow-sentinel", "menu-sentinel", "fifo-fence"):
        require(states[stage].get("input_pane") == target, f"{stage} reached wrong pane")
    require(all(stream.count(token) == 1 for token in SENTINELS), "sentinel missing or duplicated")
    require([stream.index(token) for token in SENTINELS] == sorted(stream.index(token) for token in SENTINELS),
            "sentinel order differs from FIFO")
    require(set(streams) == {target} and stream == "".join(SENTINELS), "unexpected terminal input or destination")
    return {"host": host, "style": style, "target": target, "sessions": [first["session"], overflow["session"], second["session"]],
            "stages": len(events), "receipts": len(records)}
