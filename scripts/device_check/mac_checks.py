"""What only the Mac can tell about a session: how the build was signed, installed
and launched, and which apps are on the iPad.

`scripts/ios/device_session.py` keeps the facts beside the collected session
(`mac.json`), and `ingest.py` asks here what they settle. A fact holds no name, no
number of a device or a team and no identifier of the old app. Each check answers
with a status of the results file and its reason; what nobody saw is
`not_observed`, never a pass.
"""
import re

GESTURE = "mac.install"
SHA = re.compile(r"[0-9a-f]{40}\Z")


def passed(why=""):
    return "pass", why


def failed(why):
    return "fail", why


def unseen(why):
    return "not_observed", why


class Session:
    """The results, the record and the Mac's facts of one session."""

    def __init__(self, results, events, mac):
        self.build = results["build"]
        self.launches = [event["pid"] for event in events if event.get("k") == "launch"]
        self.autos = {event["name"]: event for event in events if event.get("k") == "auto"}
        self.install = mac.get("install") or {}
        self.apps = self.install.get("apps") or {}
        self.entitlements = self.install.get("entitlements") or {}
        self.now = mac.get("apps_now") or {}
        self.old_key = mac.get("old_key")

    def launched(self):
        """Whether the install that is on record started this session."""
        pid = self.install.get("launched_pid")
        return bool(pid) and bool(self.launches) and pid == self.launches[0]

    def said(self, name):
        event = self.autos.get(name)
        return event["detail"] if event and event.get("ok") else None


def needs_install(check):
    """Without the record of the install nothing was seen of it."""
    def checked(session):
        if not session.install:
            return unseen("no install is on record for this session")
        return check(session)
    return checked


def verdict(ok, why):
    return passed() if ok else failed(why)


@needs_install
def signed(session):
    return verdict(session.install.get("signed") and session.launches and session.build["environment"] == "device",
                   "the install printed no signed bundle, or it never ran on a device")


@needs_install
def launched(session):
    return verdict(session.launched(), "the session runs in another process than the install launched")


def old_app(listed):
    """True, False, or None when nobody told the Mac which app that is."""
    return (listed or {}).get("old")


@needs_install
def preserved(session):
    before, after = session.apps.get("before"), session.apps.get("after")
    if old_app(before) is None or old_app(after) is None:
        return unseen("the apps on the iPad were not listed, or nobody named the old one")
    if not old_app(before):
        return unseen("the old app was gone before the install")
    return verdict(old_app(after) and after.get("yebisu"), "the old app or yebisu is missing after the install")


@needs_install
def provisioned(session):
    how = session.install.get("provisioned")
    if how == "xcode":
        return passed()
    if how == "failed":
        return failed("Xcode could not provision")
    return unseen("a valid profile was there, so Xcode was not asked")


@needs_install
def beside(session):
    after = old_app(session.apps.get("after"))
    if after is None:
        return unseen("nobody named the old app")
    return verdict(after and session.launches, "the old app is not installed beside yebisu")


def compared(check):
    @needs_install
    def checked(session):
        if not session.entitlements.get("compared"):
            return unseen(session.entitlements.get("why") or "the two signatures were not compared")
        return check(session)
    return checked


@compared
def same_entitlements(session):
    return verdict(session.entitlements["same_but_identity"], "the entitlements differ in more than the app's identity")


@compared
def isolated(session):
    if session.said("key_group") is None:
        return unseen("the app did not see the group of its own key")
    return verdict(session.entitlements["shared_groups"] == 0, "both apps have a Keychain group in common")


@compared
def apart(session):
    return verdict(session.entitlements["identities_differ"], "both apps have the same application identifier")


@needs_install
def own_group(session):
    if "own_groups" not in session.entitlements:
        return unseen("the signature of yebisu was not read")
    if session.said("key_group") is None:
        return unseen("the app did not see the group of its own key")
    return verdict(session.entitlements["own_groups"] == "one", "yebisu is signed for another Keychain group than its own")


def finished(session):
    """What is wrong with the install as a whole, if anything."""
    install = session.install
    for ok, why in ((install.get("recipe"), "the command was not that of just ipad with --session"),
                    (install.get("installed"), "the install did not finish on the wanted iPad"),
                    (install.get("exit") == 0, f"the command ended with {install.get('exit')}"),
                    (install.get("commit") == session.build["commit"], "the session runs another commit than was installed")):
        if not ok:
            return why
    return None


@needs_install
def installed(session):
    why = finished(session)
    return failed(why) if why else passed()


@needs_install
def from_main(session):
    why = finished(session)
    if why:
        return failed(why)
    main = session.install.get("main")
    if not main:
        return unseen("nobody asked origin for its main")
    if main != session.build["commit"]:
        return unseen("the build is not the head of main")
    return passed()


@needs_install
def exact_head(session):
    commit = session.build["commit"]
    if not SHA.match(commit):
        return failed("the build names no clean commit")
    return verdict(commit == session.install.get("commit") and session.launched(), "another commit or process was installed")


@needs_install
def connected(session):
    return verdict(session.install.get("wanted") and session.install.get("state") == "running" and session.launched(),
                   "the install did not use the wanted iPad, or the app did not stay up")


@needs_install
def running(session):
    return verdict(session.install.get("state") == "running" and session.launched(),
                   f"the summary says {session.install.get('state')}, or names another process")


@needs_install
def log_copied(session):
    return verdict(session.install.get("log_path") and session.launches
                   and session.launches[0] in session.install.get("log_pids", []),
                   "the log was not copied to its path, or has no line of this process")


@needs_install
def kept_old_app(session):
    after, now = old_app(session.apps.get("after")), old_app(session.now)
    if after is None or now is None:
        return unseen("the apps were not listed after the session, or nobody named the old one")
    return verdict(after and now, "the old app is not on the iPad any more")


def old_fingerprint(session):
    seen = session.said("old_key")
    if seen is None or not session.old_key:
        return unseen("the old app's key was not copied")
    return verdict(seen == session.old_key, "ssh-keygen prints another fingerprint than the app")


@needs_install
def product(session):
    found = session.install.get("product") or {}
    if session.build["environment"] != "device" or not found.get("name"):
        return unseen("the product name of the iPad is not on record")
    return verdict(found.get("type") == session.build["model"], "the install went to another model")


ITEMS = {
    # keep-sorted start
    "dc-157/1.3": from_main,
    "dc-log-p8/log-2.6": running,
    "dc-log-p8/log-2.7": log_copied,
    "dc-p0p1/p0-box6.2": beside,
    "dc-p0p1/p0-box7.1": same_entitlements,
    "dc-p0p1/p0-box7.2": isolated,
    "dc-p0p1/p0-setup.10": preserved,
    "dc-p0p1/p0-setup.13": provisioned,
    "dc-p0p1/p0-setup.2": connected,
    "dc-p0p1/p0-setup.7": signed,
    "dc-p0p1/p0-setup.9": launched,
    "dc-p0p1/p1.4": installed,
    "dc-p11-154/P11-1.3": exact_head,
    "dc-p2/2.2": old_fingerprint,
    "dc-p2/2.4": kept_old_app,
    "dc-p2/8.2": apart,
    "dc-p2/8.4": own_group,
    "scroll/row-1.1": product,
    # keep-sorted end
}


def settle(results, events, mac):
    """The items the Mac settles, as the results file writes them."""
    session = Session(results, events, mac)
    found = []
    for item, check in ITEMS.items():
        status, why = check(session)
        one = {"item": item, "status": status, "gestures": [GESTURE], "earlier_failures": 0}
        if why:
            one["why"] = why
        if item == "scroll/row-1.1" and status == "pass":
            one["notes"] = [{"name": "product", "value": f"{session.install['product']['name']} ({session.build['model']})"}]
        found.append(one)
    return found
