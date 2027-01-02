"""What the race scripts share: small steps and the answers they aim."""

ALLOW, DENY = {"do": "allow"}, {"do": "deny", "message": "これは実行しないでください。"}


def step(name, of=None, **extra):
    return {"do": name, **({"of": of} if of else {}), **extra}


def hook(of, answer, **extra):
    return step("hook", of, answer=answer, **extra)


def pick(of, answer):
    return step("pick", of, answer=answer)
