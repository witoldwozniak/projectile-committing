#!/usr/bin/env python3
"""Stands in for Baku's command in tests. It answers the few calls that this app makes in the shape that Baku 0.7.5 does,
and has none of its code. Its builds are JSON. Beside the link that it is called by, `gpu` says that there is a graphics card, and `calls` gets
what was asked."""

import base64
import json
import os
import re
import sys
import time

PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="
HERE = os.path.dirname(os.path.abspath(sys.argv[0]))


def fail(message):
    print(json.dumps({"error": {"code": "ERROR", "message": message}, "ok": False}), file=sys.stderr)
    sys.exit(1)


def thing(name, kind, location):
    return {"name": name, "type": kind, "location": location, "rotation_euler": [0, 0, 0], "scale": [1, 1, 1],
            "hide_render": False}


def main():
    _, session, command, *rest = sys.argv[1:]
    given = dict(zip((name.removeprefix("--") for name in rest[::2]), rest[1::2]))
    with open(os.path.join(HERE, "calls"), "a") as calls:
        calls.write(json.dumps([command, given]) + "\n")
    kept = os.path.join(HERE, session)
    state = json.load(open(kept)) if os.path.exists(kept) else {"path": None, "objects": []}
    answer = {}
    if os.path.exists(os.path.join(HERE, "lingers")):
        # Leaves a program behind that keeps the output open.
        if os.fork() == 0:
            time.sleep(8)
            os._exit(0)
    if command == "session.reset":
        state = {"path": None, "objects": []}
    elif command == "session.open":
        assert given["run_scripts"] == "false"
        try:
            state = {"path": given["path"], "objects": json.load(open(given["path"]))}
        except ValueError:
            fail("this is no build")
    elif command == "session.info":
        answer = {"path": state["path"]}
    elif command == "session.save":
        assert given["copy"] == "true"
        json.dump(state["objects"], open(given["path"], "w"))
    elif command == "session.shutdown":
        os.remove(kept)
        return print('{"bye": true}')
    elif command == "scene.inspect":
        for one in state["objects"]:
            if one["type"] == "MESH":
                x, y, z = one["location"]
                one["world_bbox"] = {"min": [x - 1, y - 1, z - 1], "max": [x + 1, y + 1, z + 1]}
        answer = {"objects": state["objects"]}
    elif command == "script.run":
        found = re.match(r"const change = (.*);\n", given["code"])
        if not found:
            state["objects"] = [thing("Cube", "MESH", [0, 0, 1]), thing("Sun", "LIGHT", [4, -4, 6])]
        else:
            change = json.loads(found[1])
            one = next((one for one in state["objects"] if one["name"] == change["object"]), None)
            if one is None:
                fail("<program>:3:20: Error: This object is not there any more.")
            if os.path.exists(os.path.join(HERE, "breaks")):
                one["name"] = "Half"
                json.dump(state, open(kept, "w"))
                fail("<program>:5:1: Error: it broke in the middle.")
            if change["remove"]:
                state["objects"].remove(one)
            for ours, theirs in {"name": "name", "location": "location", "rotation": "rotation_euler", "scale": "scale"}.items():
                if isinstance(change[ours], list):
                    one[theirs] = [was if new is None else new for was, new in zip(one[theirs], change[ours])]
                elif change[ours] is not None:
                    one[theirs] = change[ours]
    elif command == "render.frame":
        if given.get("engine") != "CYCLES" and not os.path.exists(os.path.join(HERE, "gpu")):
            fail("BLENDER_WORKBENCH renders need the GPU, but this daemon was started without GPU init (gpu = false)")
        open(given["path"], "wb").write(base64.b64decode(os.environ.get("STAND_IN_PICTURE", PNG)))
    else:
        fail(f"Unknown command '{command}'")
    json.dump(state, open(kept, "w"))
    print(json.dumps(answer))


main()
