# voice

The program that listens and speaks, beside the window. It opens the microphone, finds out when the user has finished,
lets [Hex](https://github.com/anomalyco/hex) write down what they said, and reads the agent's answer out. What the window
shows of it is in [`voice-view`](../voice-view/src/lib.rs).

Everything runs on the user's computer. The network is used only to download a model after the user agreed to its license.

## What it needs

- Linux with an x86-64 processor.
- PipeWire with its program `pw-cat`, in the package `pipewire-utils` (Fedora) or `pipewire-bin` (Debian, Ubuntu).
- Hex, running, with a model that knows the language, such as Parakeet v3 for English and Polish.
- For VoxCPM2 a graphics card with a Vulkan driver. No voice needs CUDA or Python.

## How it fits together

```mermaid
flowchart LR
  window["the window"] <-->|"a line of JSON each"| program
  mic["pw-cat: microphone"] --> echo["echo.rs: takes the app's own voice out"]
  echo --> ears["ears.rs: does someone speak, have they finished"]
  ears --> talk["talk.rs: whose turn it is, what is said next, what was heard"]
  talk --> hex["Hex: writes it down"]
  talk --> voices["voices.rs: a sentence becomes sound"]
  voices --> speaker["pw-cat: speaker"]
  speaker -->|"what was played"| echo
  subgraph program["program.rs: threads, files, what the window asks"]
    echo
    ears
    talk
  end
```

- **`talk.rs`** is the conversation. It has no clock, no threads and no devices: sound comes in 10 ms at a time, and what
  has to be done elsewhere comes out as a list. Its tests play whole conversations.
- **`wire/`** has what the window and this program say to each other, with [examples](wire/examples.json) that both are
  tested against. The program ends when its input ends.
- **`spoken.rs`** makes sentences of an answer while it is being written. Code, tables and lists of more than five entries
  stay on the screen.
- **`policy.json`** has all times and thresholds, **`voices.json`** the voices with their files, checksums and licenses,
  **`phrases.json`** what the program says in its own words, and **`polish.json`** the English words that Polish voices
  need spelled their way.

| Voice | Language | Runs in | License of the model |
|---|---|---|---|
| Phonon 31M | English | this program (`ptts`) | Apache 2.0 |
| Kokoro 82M | English | `llama-server` | Apache 2.0 |
| ZONOS3-Mini | English | `llama-server` | Apache 2.0 |
| Supertonic 3, female and male | Polish | this program (ONNX Runtime) | OpenRAIL-M |
| Reverb | Polish | `llama-server` | CC BY-NC 4.0: not for commercial use |
| VoxCPM2 | Polish | `llama-server` | Apache 2.0 |

`llama-server` is llama.cpp's own program in its Vulkan build. It uses the graphics card when there is one and the processor
otherwise, listens only on this computer behind a key that is made anew each time, and ends with this program.

VoxCPM2 makes up a new voice for each sentence. So it first says a sentence in a voice that is only described, and then
speaks like that recording of its own. No voice is copied from a person.

## Files

| What | Where |
|---|---|
| Models and programs | `~/.local/share/projectile-committing/voices/`, or where `PROJECTILE_VOICES` says |
| Choices, measurements and added voices | `~/.config/projectile-committing/voice.json` |

## Adding a voice

Any model that `llama-server` can speak with works, and other voices of the models above. Copy a description like this one
and choose "Add a voice from the clipboard" in the voice settings. `voices.json` has more
examples, with folders in the names, which an added voice doesn't have.

```json
{
  "id": "kokoro-m",
  "name": "Kokoro, male",
  "language": "en",
  "speaks": {
    "llama": {
      "model": "Kokoro-82M-F32.gguf",
      "sound": "mmproj-Kokoro-82M-F16.gguf",
      "voice": "am_michael",
      "language": "en"
    }
  },
  "licenses": [
    { "name": "Apache-2.0", "of": "Kokoro 82M", "url": "https://www.apache.org/licenses/LICENSE-2.0" }
  ],
  "files": [
    {
      "to": "Kokoro-82M-F32.gguf",
      "from": "https://huggingface.co/ggml-org/Kokoro-82M-GGUF/resolve/ed4a98eab16351c7d803ff011e88267a5b036666/Kokoro-82M-F32.gguf",
      "bytes": 61774240,
      "sha256": "be19298184f1a2577eb20e4689f1e2b315cbf474c39e113f192991fef3c85c6e"
    },
    {
      "to": "mmproj-Kokoro-82M-F16.gguf",
      "from": "https://huggingface.co/ggml-org/Kokoro-82M-GGUF/resolve/ed4a98eab16351c7d803ff011e88267a5b036666/mmproj-Kokoro-82M-F16.gguf",
      "bytes": 208456512,
      "sha256": "071d20f53b7c5d64b08a24bff5dfb77c2ea0df843a7c6c2356998a735ec6929d"
    }
  ]
}
```

Files come over https, and each needs its checksum. They get plain names in a folder of the voice's own, and only kinds
that the engine reads as data: `.gguf`, and `.json`, `.safetensors` or `.onnx` for the models that run in this program. So
a description can't bring a program, and removing the voice leaves the files of the others alone. A file that another
voice has already is copied and not downloaded again.

## Work on it

```sh
cargo test -p voice -p voice-wire        # without models, in seconds
cargo test -p voice --features models --release --test conversation -- --test-threads 1   # 0.5 GB of models
cargo test -p voice --features models --release --test models -- --test-threads 1         # 8 GB, every voice
```

The tests with models play recordings, made with these voices, into a made-up room where the speaker comes back into the
microphone. They run in real time, one after the other. With `VOICE_HEX` naming the `local-api.json` of a running Hex, it
writes down what was said and what was played, and the tests compare that with what should have been. `VOICE_OUT` names a
folder for the recordings.

To talk to the program without the window, run it and type what the window would say:

```sh
cargo run -p voice --release
{"ask":"install","what":"listening","licenses":["MIT","BSD-2-Clause"]}
{"ask":"install","what":"phonon","licenses":["Apache-2.0"]}
{"ask":"listen"}
{"ask":"answer","id":"a","text":"Hello. I can hear you. "}
```
