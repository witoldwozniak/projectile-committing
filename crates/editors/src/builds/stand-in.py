#!/usr/bin/env python3
"""Stands in for Baku's command in tests. It has none of its code. Whatever it answers is in `recorded.json` too, which
the real Baku 0.7.5 answered, and a test compares the two. Its builds are JSON.

Files beside the link that it is called by change it: `gpu` says that there is a graphics card, `version` which version
this is, `ends` before which call the session ends by itself, once, and `strays` after which call the session has another
scene and still says that it has the file, always. `calls` gets what was asked."""

import base64
import json
import os
import re
import sys
import time

PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="
HERE = os.path.dirname(os.path.abspath(sys.argv[0]))


def fail(code, message):
    print(json.dumps({"error": {"code": code, "message": message}, "ok": False}), file=sys.stderr)
    sys.exit(1)


def thing(name, kind, location, rotation=(0, 0, 0)):
    return {"name": name, "type": kind, "location": location, "rotation_euler": list(rotation), "scale": [1, 1, 1],
            "hide_render": False}


def own():
    """What Baku has open when nobody has asked for a file."""
    return [thing("Camera", "CAMERA", [7.35889, -6.92579, 4.95831], [1.10932, 0, 0.81493]),
            thing("Cube", "MESH", [0, 0, 0]),
            thing("Light", "LIGHT", [4.07625, 1.00545, 5.90386], [0.65033, 0.05522, 1.86639])]


def says(name):
    path = os.path.join(HERE, name)
    return open(path).read() if os.path.exists(path) else None


def main():
    _, session, command, *rest = sys.argv[1:]
    given = dict(zip((name.removeprefix("--") for name in rest[::2]), rest[1::2]))
    with open(os.path.join(HERE, "calls"), "a") as calls:
        calls.write(json.dumps([command, given]) + "\n")
    kept = os.path.join(HERE, session)
    state = json.load(open(kept)) if os.path.exists(kept) else {"path": "", "objects": own()}
    answer = {}
    if os.path.exists(os.path.join(HERE, "lingers")):
        # Leaves a program behind that keeps the output open.
        if os.fork() == 0:
            time.sleep(8)
            os._exit(0)
    if says("ends") == command:
        os.remove(os.path.join(HERE, "ends"))
        state = {"path": "", "objects": own()}
        json.dump(state, open(kept, "w"))
    if command == "session.reset":
        state = {"path": "", "objects": []}
    elif command == "session.open":
        assert given["run_scripts"] == "false"
        try:
            state = {"path": given["path"], "objects": json.load(open(given["path"]))}
        except ValueError:
            fail("BLENDER_ERROR", f"Error: File format is not supported in file \"{given['path']}\"\n")
    elif command == "session.info":
        answer = {"filepath": state["path"], "build": {"version": says("version") or "0.7.5"}}
    elif command == "session.save":
        assert given["copy"] == "true"
        json.dump(state["objects"], open(given["path"], "w"))
    elif command == "session.shutdown":
        os.remove(kept)
        return print('{"bye": true, "exited": true}')
    elif command == "scene.inspect":
        for one in state["objects"]:
            if one["type"] == "MESH":
                x, y, z = one["location"]
                one["world_bbox"] = {"min": [x - 1, y - 1, z - 1], "max": [x + 1, y + 1, z + 1]}
        answer = {"objects": state["objects"]}
    elif command == "script.run":
        found = re.match(r"const change = (.*);\n", given["code"])
        if not found:
            state["objects"] = [thing("Cube", "MESH", [0, 0, 1]), thing("Sun", "LIGHT", [4, -4, 6], [0.7, 0.3, 0.6])]
        else:
            change = json.loads(found[1])
            one = next((one for one in state["objects"] if one["name"] == change["object"]), None)
            if one is None:
                fail("SCRIPT_ERROR", "<program>:3:20: Error: This object is not there any more.")
            if os.path.exists(os.path.join(HERE, "breaks")):
                one["name"] = "Half"
                json.dump(state, open(kept, "w"))
                fail("SCRIPT_ERROR", "<program>:5:1: Error: it broke in the middle.")
            if change["remove"]:
                state["objects"].remove(one)
            for ours, theirs in {"name": "name", "location": "location", "rotation": "rotation_euler", "scale": "scale"}.items():
                if isinstance(change[ours], list):
                    one[theirs] = [was if new is None else new for was, new in zip(one[theirs], change[ours])]
                elif change[ours] is not None:
                    one[theirs] = change[ours]
    elif command == "render.frame":
        if given.get("engine") != "CYCLES" and not os.path.exists(os.path.join(HERE, "gpu")):
            fail("INVALID_STATE", "BLENDER_WORKBENCH renders need the GPU, but this daemon was started without GPU init (gpu = false)")
        open(given["path"], "wb").write(base64.b64decode(os.environ.get("STAND_IN_PICTURE", PNG)))
    else:
        fail("UNKNOWN", f"Unknown command '{command}'")
    if says("strays") == command:
        state["objects"] = own()
    json.dump(state, open(kept, "w"))
    print(json.dumps(answer))


main()
