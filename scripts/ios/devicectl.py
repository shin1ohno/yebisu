"""Read the JSON files `xcrun devicectl ... --json-output FILE` writes.

Standard library only; run with `python3 -I`.

    resolve FILE [WANTED]
        From `devicectl list devices` output, print IDENTIFIER, UDID,
        TUNNEL_STATE, and NAME separated by the unit separator (0x1F) for the
        physical iOS device WANTED names by name, CoreDevice identifier, or
        hardware UDID, or for the only physical iPad when WANTED is empty.
        Exit 1 when none or several match, and 3 when it is unpaired, without
        Developer Mode, or reports no identifier or hardware UDID.
    error-code FILE
        Print the CoreDevice error code a failed command recorded, if any.
    launched-pid FILE
        Print the process identifier `device process launch` reported.
    running FILE PID
        Exit 0 when `device info processes` lists PID, else 1.

devicectl's result shapes vary between Xcode releases beyond the device list,
so the process readers look for `processIdentifier` anywhere in the result
rather than at one key path.
"""

import json
import sys

# Not a tab: bash's `read` merges runs of whitespace delimiters, so an empty
# field would shift every later one into the wrong variable.
SEPARATOR = "\x1f"


def load(path):
    with open(path, encoding="utf-8") as file:
        return json.load(file)


def physical_ios(device):
    current = device.get("properties", {}).get("hardware", {})
    legacy = device.get("hardwareProperties", {})
    reality = consistent(current.get("reality"), legacy.get("reality"), "reality")
    platform = consistent(current.get("platform"), legacy.get("platform"), "platform")
    return reality == "physical" and platform == "iOS"


def text(value):
    """A string field, or "" when devicectl left it out or gave another type."""
    return value if isinstance(value, str) else ""


def consistent(current, legacy, label):
    current, legacy = text(current), text(legacy)
    if current and legacy and current != legacy:
        raise Unresolved(f"conflicting device {label}", status=3)
    return current or legacy


def developer_mode(value):
    if isinstance(value, dict):
        if len(value) != 1:
            raise Unresolved("ambiguous device Developer Mode", status=3)
        return next(iter(value))
    return text(value)


def describe(device):
    properties = device.get("properties", {})
    hardware = properties.get("hardware", {})
    state = properties.get("state", {})
    connection = properties.get("connection", {})
    software = properties.get("software", {})
    old_hardware = device.get("hardwareProperties", {})
    old_state = device.get("deviceProperties", {})
    old_connection = device.get("connectionProperties", {})
    return {
        "identifier": text(device.get("identifier")),
        "udid": consistent(hardware.get("udid"), old_hardware.get("udid"), "UDID"),
        "name": consistent(state.get("name"), old_state.get("name"), "name"),
        "type": consistent(hardware.get("deviceType"), old_hardware.get("deviceType"), "type"),
        "tunnel": text(old_connection.get("tunnelState")),
        "connection_state": text(connection.get("state")),
        "pairing": consistent(connection.get("pairingState"), old_connection.get("pairingState"), "pairing"),
        "developer_mode": consistent(developer_mode(state.get("developerModeStatus")),
                                     old_state.get("developerModeStatus"), "Developer Mode"),
        "marketing_name": consistent(hardware.get("marketingName"), old_hardware.get("marketingName"), "marketing name"),
        "product_type": consistent(hardware.get("productType"), old_hardware.get("productType"), "product type"),
        "os_version": consistent(software.get("osVersionNumber", {}).get("stringValue"),
                                 old_state.get("osVersionNumber"), "OS version"),
        "os_build": consistent(software.get("osBuildVersions", {}).get("buildVersion", {}).get("name"),
                               old_state.get("osBuildUpdate"), "OS build"),
        "ddi_available": old_state.get("ddiServicesAvailable"),
    }


class Unresolved(Exception):
    def __init__(self, message, status=1):
        super().__init__(message)
        self.status = status


def resolve(document, wanted=""):
    devices = [
        describe(device)
        for device in document.get("result", {}).get("devices", [])
        if physical_ios(device)
    ]
    if wanted:
        matches = [
            device
            for device in devices
            if wanted in (device["identifier"], device["udid"], device["name"])
        ]
        if not matches:
            raise Unresolved(f"no paired iOS device is named or has the identifier '{wanted}'")
    else:
        matches = [device for device in devices if device["type"] == "iPad"]
        if not matches:
            raise Unresolved("no iPad has been paired with this Mac")
    if len(matches) > 1:
        names = ", ".join(f"{device['name']} ({device['identifier']})" for device in matches)
        raise Unresolved(f"several devices match; choose one with --device: {names}")
    device = matches[0]
    if device["pairing"] != "paired":
        raise Unresolved(f"{device['name']} is not paired with this Mac", status=3)
    if device["developer_mode"] != "enabled":
        raise Unresolved(
            f"{device['name']} does not have Developer Mode enabled"
            " (Settings > Privacy & Security > Developer Mode)",
            status=3,
        )
    for field, label in (("identifier", "CoreDevice identifier"), ("udid", "hardware UDID")):
        if not device[field] or SEPARATOR in device[field]:
            raise Unresolved(
                f"{device['name'] or 'the device'} reports no {label}; connect it and unlock it",
                status=3,
            )
    return device


def find_values(node, key):
    if isinstance(node, dict):
        for name, value in node.items():
            if name == key:
                yield value
            yield from find_values(value, key)
    elif isinstance(node, list):
        for item in node:
            yield from find_values(item, key)


def error_code(document):
    error = document.get("error")
    if isinstance(error, dict) and isinstance(error.get("code"), int):
        return error["code"]
    return None


def launched_pid(document):
    return next(
        (value for value in find_values(document.get("result", {}), "processIdentifier")
         if isinstance(value, int)),
        None,
    )


def running(document, pid):
    return pid in find_values(document.get("result", {}), "processIdentifier")


def main(argv):
    if len(argv) < 2:
        print(__doc__, file=sys.stderr)
        return 2
    command, path, rest = argv[0], argv[1], argv[2:]
    document = load(path)
    if command == "resolve":
        try:
            device = resolve(document, rest[0] if rest else "")
        except Unresolved as error:
            print(f"error: {error}", file=sys.stderr)
            return error.status
        fields = (device["identifier"], device["udid"], device["tunnel"], device["name"])
        print(*(field.replace(SEPARATOR, " ") for field in fields), sep=SEPARATOR)
    elif command == "error-code":
        code = error_code(document)
        if code is not None:
            print(code)
    elif command == "launched-pid":
        pid = launched_pid(document)
        if pid is None:
            return 1
        print(pid)
    elif command == "running" and rest and rest[0].isdigit():
        return 0 if running(document, int(rest[0])) else 1
    else:
        print(__doc__, file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
