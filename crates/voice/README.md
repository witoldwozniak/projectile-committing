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
- **`aloud.rs`** turns signs into words, from **`symbols.json`**. What has no sure meaning is named, such as "slash". Nothing
  is left out in silence, because the user acts on what they hear.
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

## When the microphone is open

- With "Just talk" it is open from "Listen" to "Stop". With a key it is open only while the key is held.
- It closes and stays closed when the screen is locked, when the microphone is unplugged, and after one turn of 5 minutes.
  Listening goes on only when the user asks for it.
- It never opens while the screen is locked, such as when a voice has just been downloaded and nobody is there. Not every
  desktop says whether the screen is locked. Then it opens only after a press of the user's, and they are told why.
- Only a real microphone counts. The sound of the speaker, which PipeWire offers when there is no other, doesn't.
- What was said belongs to the thread that was open when it began, and comes back with that thread's name.
- For the first 1.5 seconds that it speaks after the microphone opened, talking doesn't interrupt it. The canceller has to
  learn the room first, or the voice would stop itself. The bar says so, and "Quiet" and the key work at any time. Only a
  word or two alone stays without effect.
- What the user began to say in that time is never sent by itself, because the canceller can have taken away a "don't". It
  stands in the bar, with "Send" and "Change". The voice reads it back once and asks whether to send it. "Yes, send it" or
  "no" answers that question for 20 seconds, unless something else is said in between. Words of more than 300 letters aren't
  read back, so only the screen can send them. An approval is never given by voice. When it isn't clear when they began, the
  recording is cleaned once more and searched for their voice.

## When a turn is over

1. After 0.2 seconds of silence, Smart Turn listens whether the sentence sounds finished. If so, it is written down after
   0.6 seconds. If the model is unsure, that happens after 1.8 seconds, and if it hears that more will come, after the
   longest pause. That is 3 seconds with the usual patience. Somebody who talked for less than 2.5 seconds may have given an
   answer such as "Not yet." or "Nie trzeba.", which often doesn't sound finished. So that is written down after 0.6
   seconds in any case, and sent if it stands in **`finished.json`**. If it is empty, it was a cough, and the voice goes on.

   A wait is shorter only for what does no harm when more was to come. What gives leave, such as "Yes" or "Go ahead", can
   be followed by "but not the last one". So it is never in that list, and unless it sounds finished, it waits for the
   longest pause. **`leave.json`** has the words that such a text begins with. While "Should I send it?" is open, that is
   true of every yes, and a no counts at once.
2. A text that surely stops in the middle of a sentence gets that longest pause too, by its last word in
   **`unfinished.json`**, such as "i" or "because". In doubt it is finished, so that nobody waits who has said everything.
3. Who goes on within 5 seconds after their words were sent, before anything was said, goes on with that message
   (`voice-view/src/joining.rs`). As long as the agent hasn't read it, it becomes one message. Once the agent has read it,
   both the agent and the chat are told that the next message belongs to it. "Do not delete the branch." and "Only the old
   recordings in it." must not arrive apart, so the second waits until it is known what became of the first, and the bar
   says so. If the first came back, or nothing was heard of it for 5 seconds, the second goes into the text box. Whoever
   holds a key decides themselves where a message ends.

Measured with sentences of two synthetic voices and Hex, with a pause of 1.5 seconds at many places, also inside words:

| | Pauses | Taken for the end by the sound | Still two messages after the last word was read | Recognized as going on |
|---|---|---|---|---|
| Polish | 164 | 65 | 47 | 47 |
| English | 76 | 28 | 28 | 28 |

So the joining does most of the work. None of 80 real ends was delayed by the words. Of 2.2 million sentences from
[Tatoeba](https://tatoeba.org) they would delay 1 in 1,400 in Polish and 1 in 3,900 in English, mostly such that end with
"...".

How long somebody waits who has finished, with 180 other sentences from Tatoeba, spoken by the same two voices. Nothing was
chosen by looking at them:

| | Sent after 0.6 s | after 1.8 s | after 3 s |
|---|---|---|---|
| Without the 1.8 seconds and the lists | 157 | – | 23 |
| With them | 157 | 16 | 7 |

Of the 47 answers in the list, 9 waited for 3 seconds without it, and none does with it. A pause to think that is shorter
than 1.8 seconds isn't cut off more often. Of 240 pauses in the middle of a sentence, 54 end the turn after 1.8 seconds
instead of 3, and what follows is joined.

## When something doesn't answer

- `llama-server` is started again when it died or when nothing came of a sentence for much
  longer than a slow computer needs, which is 30 to 80 seconds. The sentence goes on where
  it was. "Quiet" doesn't wait for it.
- Voices are closed 5 minutes after the last conversation.
- A voice that leaves out a part of a sentence is noticed by its length, and the user is told.
- A download ends when nothing came for a minute, and can be cancelled.

## In the window

`crates/app/src/parts/voice.rs` connects this program and [`voice-view`](../voice-view/src/lib.rs) with the window. Nothing
else of the app knows them.

- **The program** is `projectile-committing-voice`, in the folder of the window's own. It starts when voice is first asked for
  something, and ends with the window. When it isn't there or ends by itself, the window says so, and shows that nobody
  listens.
- **The bar** stands in the place of the text box. What waits for an answer stands above it, because the microphone stays
  open meanwhile. Words go out with the agent, model and permission mode that were picked beside the text box.
- **Only one window listens** for each user. The program holds the lock `~/.config/projectile-committing/voice.lock` from
  "Listen" to "Stop", with the thread's name in it, and the system lets go of it when the program dies. Another window says
  where voice is on, and can move it to itself. A dictation takes the same lock before it records, in whichever window:
  voice stops then and says why, and can't be switched on until the dictation has ended. When voice doesn't let go within
  3 seconds, nobody dictates. A window never waits for a dictation of its own that was thrown away and that Hex still ends:
  the next one and voice take over from it. With a path of more than about 100 letters to that folder nobody can be asked,
  because the system takes only short ones for a socket, and voice has to be switched off where it is on.
- **The held key** works everywhere in the window. It counts as let go when the window loses the focus. After one turn of 5
  minutes it does nothing until it was really let go, because something may lie on it.
- **The sign** that the microphone is on stands wherever the bar can't be seen: over every other page and thread, and above
  every dialog and menu. One click on its button closes the microphone.
- **When the window closes,** the microphone closes first, also while something is still being saved.
- **Dictation** ([Text box](../text-box/src/dictation.rs)) has its own way to Hex and doesn't need this program. Only one of
  the two listens: voice ends a dictation in its own window, whose words stay, and nobody can dictate in a window where a
  thread is switched to voice.
- **Sounds** of the app are silent while the user or the agent talks, or somebody dictates.
- **In a browser** there is no program beside the window, so there is no button.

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
cargo test -p voice-view --features live --test live   # the joining, with a real OpenCode server: bun, and `bun install` in team/
cargo test -p voice --features models --release --test conversation -- --test-threads 1   # 0.5 GB of models
cargo test -p voice --features models --release --test models -- --test-threads 1         # 8 GB, every voice
```

The tests with models play recordings, made with these voices, into a made-up room where the speaker comes back into the
microphone. They run in real time, one after the other. With `VOICE_HEX` naming the `local-api.json` of a running Hex, it
writes down what was said and what was played, and the tests compare that with what should have been. `VOICE_OUT` names a
folder for the recordings.

## Try it without the window

To see whether the program itself works, talk to it in a terminal. You need a microphone, a speaker or headphones, and
the packages from "What it needs". The program answers in lines that begin with `{"tell":`. Nothing you say leaves the
computer, and no agent hears it.

1. **Open Hex** and choose a model in it that knows your language, such as Parakeet v3. Wait until Hex shows it as
   downloaded. Leave Hex open.
2. **Start the program** in the folder of this repository. The first time, building it takes some minutes. It is ready when
   a long line with `"tell":"setup"` comes.

   ```sh
   cargo run -p voice --release
   ```

3. **Download what it needs,** 90 MB in all. Paste the first line and press Enter. While it downloads, lines with
   `"tell":"installing"` count up. It is done when another long line with `"tell":"setup"` comes. Only then paste the second
   one, and wait for the same. The names in it are the licenses that you agree to. The next time you can skip this step.

   ```json
   {"ask":"install","what":"listening","licenses":["MIT","BSD-2-Clause"]}
   {"ask":"install","what":"phonon","licenses":["Apache-2.0"]}
   ```

4. **Talk.** Paste the first line and wait for `{"tell":"state","state":"listening"}`. Say a sentence and stop. A moment
   later comes `{"tell":"turn","to":"1 test","text":"…"}` with what you said. Then paste the other two lines: it reads an
   answer to you. Talk over it after a few seconds. It stops, and the next turn also says under `heard` how far you listened.

   ```json
   {"ask":"listen","to":"1 test","pressed":true,"name":"Test","take":false}
   {"ask":"answer","answer":"a","part":0,"text":"All of the tests pass now. The first one was too slow, because it waited for the disk each time. I have changed it so that it keeps the file in memory. That makes the whole run about twice as fast. "}
   {"ask":"answer_done","answer":"a","part":0}
   ```

   To hear an answer again, write another letter than `a` in both lines.
5. **Stop.** `{"ask":"stop"}` closes the microphone, and Ctrl+D ends the program. Locking the screen closes the microphone too.

When something is wrong, a line with `"tell":"problem"` says what, such as that Hex isn't running or that there is no
microphone. When a download fails, paste its line again: what is there already stays. For Polish, download the voice with
`{"ask":"install","what":"supertonic-f","licenses":["OpenRAIL-M"]}` (400 MB) and write the answer in Polish.
