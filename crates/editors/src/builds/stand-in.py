#!/usr/bin/env python3
"""Stands in for Baku's command in tests. It has none of its code. Whatever it answers is in `recorded.json` too, which
the real Baku 0.7.5 answered, and a test compares the two. Its builds are JSON.

Files beside the link that it is called by change it: `gpu` says that there is a graphics card, `version` which version
this is, `long` that the result of a script comes in a file,
`cut` how many objects are missing in a list, `ends` before which call the session ends by itself, once, and `strays` after which call the session has another
scene and still says that it has the file, always, and `half` that somebody else is in the middle of saving the file when it is
opened, once. `calls` gets what was asked."""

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
        if says("half") is not None:
            os.remove(os.path.join(HERE, "half"))
            whole = open(given["path"]).read()
            open(given["path"], "w").write(whole[:40])
            if os.fork() == 0:
                os.closerange(0, 3)
                time.sleep(0.3)
                open(given["path"], "w").write(whole)
                os._exit(0)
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
        cut = int(says("cut") or 0)
        answer = {"objects": state["objects"][cut:], "objects_total": len(state["objects"])}
    elif command == "script.run":
        code = given["code"]
        found = re.search(r"^const \[change, was, OTHER, HELD\] = (.*);$", code, re.M)
        if "bpy.ops.mesh.primitive_cube_add" in code:
            state["objects"] = [thing("Cube", "MESH", [0, 0, 1]), thing("Sun", "LIGHT", [4, -4, 6], [0.7, 0.3, 0.6])]
            answer = {"result": 3}
        elif code.startswith("C.scene.frame_set("):
            pass
        elif "one.rotation_quaternion = " in code:
            state["objects"][0]["turned"] = [1.5707963, 0, 0]
            answer = {"result": None}
        elif ".driver_add(" in code:
            state["objects"][0].update(held=True, location=[6, *state["objects"][0]["location"][1:]])
            answer = {"result": None}
        elif code.startswith("'x'.repeat("):
            answer = {"result": None, "result_file": "/tmp/answer"}
        elif not found:
            # What an object says about its turn when `rotation_euler` doesn't.
            answer = {"result": [[one["name"], one["turned"]] for one in state["objects"] if "turned" in one]}
            if says("long"):
                name = os.path.join(HERE, "result.json")
                json.dump(answer["result"], open(name, "w"))
                answer = {"result": None, "result_file": name}
        else:
            change, was, other, held = json.loads(found[1])
            one = next((one for one in state["objects"] if one["name"] == change["object"]), None)
            if one is None:
                fail("SCRIPT_ERROR", "<program>:36:20: Error: This object is not there any more.")
            stood = {"location": one["location"], "rotation": one.pop("turned", one["rotation_euler"]), "scale": one["scale"]}
            if any(abs(a - b) > 1e-4 for part in stood for a, b in zip(stood[part], was[part])):
                fail("SCRIPT_ERROR", f"<program>:40:1: Error: {other}")
            if one.get("held") and change["location"]:
                fail("SCRIPT_ERROR", f"<program>:60:1: Error: {held}")
            if says("breaks") is not None:
                one["name"] = "Half"
                json.dump(state, open(kept, "w"))
                fail("SCRIPT_ERROR", "<program>:55:1: Error: it broke in the middle.")
            answer = {"result": None}
            if change["remove"]:
                state["objects"].remove(one)
            else:
                stands = {part: [was if new is None else new for was, new in zip(stood[part], change[part] or [None] * 3)]
                          for part in stood}
                one.update(name=change["name"] or one["name"], location=stands["location"], scale=stands["scale"],
                           rotation_euler=stands["rotation"])
                answer = {"result": stands}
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
