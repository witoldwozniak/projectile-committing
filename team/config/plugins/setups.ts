// OpenCode loads what lies in this folder, also when it can't read opencode.json. This plugin keeps denied what that file
// denied until then (../setups/settings.ts), so it may not depend on a line in it.

export { default } from "../setups/index.ts"
