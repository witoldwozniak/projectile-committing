# Trying the window without a paid model

`model.ts` is a stand-in for a model. What you write to it decides what it does, such as `run`, `ask`, `subagent`,
`slow` or `show README.md right line 10-20`. The full list is at the top of the file.

1. Give the server a home of its own, so nothing touches your OpenCode. In `$H/.config/opencode/opencode.json`:

   ```json
   {
     "update": "disable",
     "share": "disabled",
     "model": "standin/standin",
     "providers": {
       "standin": {
         "name": "Stand-in",
         "package": "@opencode/ai/providers/openai-compatible",
         "settings": { "baseURL": "http://127.0.0.1:4555/v1", "apiKey": "none" },
         "models": { "standin": { "name": "Stand-in" } }
       }
     },
     "permissions": [{ "action": "shell", "resource": "*", "effect": "ask" }],
     "plugins": [{ "package": "/path/to/this/repository/team/config/canvas", "options": { "panes": 6 } }]
   }
   ```

2. Run `bun install` in `team/`, then start the model, the server and the window, each in a terminal of its own:

   ```sh
   bun dev/model.ts
   cd "$PROJECT" && env -i PATH="$PATH" HOME="$H" OPENCODE_SERVER_PASSWORD=test \
     /path/to/this/repository/team/node_modules/@opencode/cli-linux-x64/bin/opencode serve --port 4556
   OPENCODE_SERVER_URL=http://127.0.0.1:4556 OPENCODE_SERVER_PASSWORD=test cargo run -- "$PROJECT"
   ```

On a computer without a screen, such as a cloud session, start `Xvfb :7 -screen 0 1400x900x24` and run the window with
`DISPLAY=:7 WAYLAND_DISPLAY=`, and with `VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json` when it has no graphics
card. `xdotool` clicks and types, and `import -window root window.png` takes a picture.
