# Third-party notices

What this repository contains of other projects, beside the packages that Cargo and bun fetch.

| What | Where | License |
|---|---|---|
| [Excalidraw](https://github.com/excalidraw/excalidraw) 0.18.1 and the packages that it uses | `crates/editors/web/whiteboard/dist/` | MIT and others, each with its text in [licenses.txt](crates/editors/web/whiteboard/dist/licenses.txt) |
| Fonts that come with Excalidraw | `crates/editors/web/whiteboard/dist/fonts/` | SIL Open Font License 1.1 and MIT, in [fonts.txt](crates/editors/web/whiteboard/fonts.txt) |
| [Univer](https://github.com/dream-num/univer) 1.7.0 and the packages that it uses | `crates/editors/web/sheets/dist/` | Apache 2.0 and others, each with its text in [licenses.txt](crates/editors/web/sheets/dist/licenses.txt) |

Code that was taken over from other projects follows, with their licenses. Libraries that are only used keep their own.
The models of the voices are downloaded by the user, who sees their licenses first (`crates/voice/voices.json`).

## OpenCode

`team/config/setups/denied.ts` holds how permission rules match, from [OpenCode](https://github.com/anomalyco/opencode) at
`e78283a2` (`packages/core/src/util/wildcard.ts`, `packages/core/src/permission/policy.ts`).

```text
MIT License

Copyright (c) 2025 opencode

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## OpenCode's desktop app

`crates/display/src/term.rs`: how the rows of a terminal are put together, and which key is which for Ghostty. From
`packages/desktop/features/terminal-surface` of [OpenCode](https://github.com/anomalyco/opencode) at the commit that
`Cargo.toml` names.

```text
MIT License

Copyright (c) 2026 Anomaly

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Supertonic

`crates/voice/src/voices/supertonic.rs` holds how the four models of Supertonic 3 work together and how text is prepared
for them, from `rust/src/helper.rs` of [Supertonic](https://github.com/supertone-inc/supertonic) at `1e9799e9`.

```text
MIT License

Copyright (c) 2025 Supertone Inc.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
