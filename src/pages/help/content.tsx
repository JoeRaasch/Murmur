// What the Help and Privacy pages say, as data: sections of topics, each a
// list of blocks. Every claim here was checked against the code; when a
// feature changes, change its topic too. Privacy mirrors docs/PRIVACY.md.

import {
  BookA,
  FileAudio,
  FileSearch,
  HardDrive,
  History,
  KeyRound,
  Mic,
  MessageSquareText,
  Network,
  Rocket,
  Server,
  Settings,
  ShieldCheck,
  Sparkles,
  Users,
  WandSparkles,
  Wrench,
  type LucideIcon,
} from "lucide-react";
import { isValidElement, type ReactNode } from "react";

/** The user's own shortcuts and cloud model, so the guide shows what they'll actually press. */
export interface HelpContext {
  talk: string[];
  /** Null when paste-last is turned off. */
  pasteLast: string[] | null;
  /** "Claude", "ChatGPT" or "Gemini". */
  cloud: string;
  /** Command Mode's shortcut. */
  command: string[];
}

export type Block =
  | { kind: "p"; body: ReactNode }
  | { kind: "steps"; items: ReactNode[] }
  | { kind: "list"; items: ReactNode[] }
  | { kind: "keys"; rows: { keys: string[]; text: ReactNode }[] }
  | { kind: "table"; head?: [string, string]; rows: [ReactNode, ReactNode][] }
  | { kind: "note"; body: ReactNode };

export interface Topic {
  id: string;
  title: string;
  blocks: Block[];
}

export interface Section {
  id: string;
  title: string;
  icon: LucideIcon;
  topics: Topic[];
  /** Being built in parallel; shown with a "Coming soon" tag. */
  soon?: boolean;
}

const p = (body: ReactNode): Block => ({ kind: "p", body });
const steps = (...items: ReactNode[]): Block => ({ kind: "steps", items });
const list = (...items: ReactNode[]): Block => ({ kind: "list", items });
const note = (body: ReactNode): Block => ({ kind: "note", body });
const table = (rows: [ReactNode, ReactNode][], head?: [string, string]): Block => ({ kind: "table", rows, head });
const keys = (...rows: { keys: string[]; text: ReactNode }[]): Block => ({ kind: "keys", rows });

/** Small inline keycaps, for keys mentioned in a sentence. */
export function Kbd({ keys }: { keys: string[] }) {
  return (
    <span className="help-kbd-group">
      {keys.map((k, i) => (
        <span key={`${i}-${k}`}>
          {i > 0 && <span className="help-kbd-plus">+</span>}
          <kbd className="help-kbd">{k}</kbd>
        </span>
      ))}
    </span>
  );
}

/** Words you say out loud. */
const Say = ({ children }: { children: ReactNode }) => <span className="help-say">"{children}"</span>;

/** Where something is in the app: Settings → Dictation. */
const Where = ({ children }: { children: ReactNode }) => <span className="help-where">{children}</span>;

/** A file or folder path. */
const Path = ({ children }: { children: ReactNode }) => <code className="help-path">{children}</code>;

/** Plain text of a block, for search. */
export function textOf(node: ReactNode): string {
  if (node === null || node === undefined || typeof node === "boolean") return "";
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (Array.isArray(node)) return node.map(textOf).join(" ");
  if (isValidElement(node)) {
    const props = node.props as { keys?: unknown; children?: ReactNode };
    if (Array.isArray(props.keys)) return props.keys.join(" ");
    return textOf(props.children);
  }
  return "";
}

export function blockText(b: Block): string {
  switch (b.kind) {
    case "p":
    case "note":
      return textOf(b.body);
    case "steps":
    case "list":
      return b.items.map(textOf).join(" ");
    case "keys":
      return b.rows.map((r) => `${r.keys.join(" ")} ${textOf(r.text)}`).join(" ");
    case "table":
      return [...(b.head ?? []), ...b.rows.flatMap(([a, c]) => [textOf(a), textOf(c)])].join(" ");
  }
}

// ---------- Help ----------

export function helpSections({ talk, pasteLast, cloud, command }: HelpContext): Section[] {
  const talkKeys = <Kbd keys={talk} />;
  const commandKeys = <Kbd keys={command} />;
  return [
    {
      id: "getting-started",
      title: "Getting started",
      icon: Rocket,
      topics: [
        {
          id: "what-it-does",
          title: "What Murmur does",
          blocks: [
            p(
              <>
                Murmur turns your voice into text. Hold a shortcut, talk, let go, and what you said is typed into whatever
                app you're using: email, chat, documents, anything with a text box.
              </>,
            ),
            p(
              <>
                It can also transcribe meetings and calls, translate them into English, and write notes when they end. Speech
                recognition runs on this PC; nothing goes to the cloud unless you turn on a cloud feature yourself.
              </>,
            ),
          ],
        },
        {
          id: "first-run",
          title: "First-run setup",
          blocks: [
            p("The first time you open Murmur, setup walks you through a few steps:"),
            steps(
              <>
                <b>Where to keep the models.</b> They're big, so pick a drive with room. The default is{" "}
                <Path>%LOCALAPPDATA%\Murmur\components</Path>. If you already have the files (say, a copy from a colleague),
                choose that folder: Murmur checks each file and only downloads what's missing.
              </>,
              <>
                <b>What to download.</b> Murmur looks at your PC (graphics card, memory, processor) and pre-selects what
                suits it, marked <b>Recommended for this PC</b>. On a PC without a fast NVIDIA graphics card it picks lighter
                models, and asks whether you mostly dictate in English (then Parakeet, a fast English model, does dictation).
                The speech engine and speech model are required; the rest are for meetings and translation. See Components
                below.
              </>,
              <>
                <b>Downloading.</b> You can carry on once dictation is ready; the rest keep downloading in the background.
                Murmur then times a short built-in sentence to show how fast dictation is on your PC, and if it's slow it
                offers a quicker setup in one click. A download that breaks off carries on where it stopped next time.
              </>,
              <>
                <b>Your shortcut.</b> Any one to three keys. {talkKeys} is the default.
              </>,
              <>
                <b>A cloud AI model</b>, optional. Only needed for "What did I miss?", or if you want translation
                or notes done in the cloud. You can add one later.
              </>,
            ),
            p(
              <>
                To see setup again, go to <Where>Settings → Components → Run setup again</Where>.
              </>,
            ),
          ],
        },
        {
          id: "components",
          title: "Components",
          blocks: [
            p("Murmur's engines and models are downloaded separately, so you only get what you need."),
            table(
              [
                [<b>Speech engine</b>, "whisper.cpp, which turns your voice into text. Required."],
                [<b>Backup speech engine</b>, "The processor build of whisper.cpp (9 MB), on NVIDIA PCs. Takes over if the graphics card's engine won't start."],
                [
                  <b>Speech model</b>,
                  "Required. Whisper large-v3 turbo (1.6 GB, the default), turbo compact (574 MB, for smaller graphics cards), small (488 MB), base (148 MB) or tiny (78 MB) for slow PCs, or the older medium (1.5 GB) and large-v3 (3.1 GB). Pick and manage them in Settings → Speech engine.",
                ],
                [<b>English speech model</b>, "NVIDIA Parakeet, 482 MB. Fast English dictation and meetings on the processor."],
                [<b>Meeting models</b>, "Speech detection and speaker separation for meetings. About 36 MB."],
                [<b>Command model</b>, "Qwen 3.5 9B (5.7 GB) or the smaller 4B (2.7 GB), for Command Mode and polish on this PC."],
                [<b>Language model engine</b>, "llama.cpp, which runs the local translation, meeting notes, polish and Command Mode models."],
                [<b>Translation model</b>, "TranslateGemma 4B, about 2.5 GB. Translates into English on this PC."],
                [
                  <b>Notes model</b>,
                  "Qwen 3.8 27B, about 17.6 GB. Writes meeting notes on this PC. Needs about 17 GB of graphics memory, so it's off by default.",
                ],
              ],
              ["Component", "What it's for"],
            ),
            p(
              <>
                Each file is checked against a fingerprint built into Murmur before it's installed, so a damaged or
                swapped download is never used. Download or retry any of them in <Where>Settings → Components</Where>.
              </>,
            ),
            p(
              <>
                <b>Already have one of the models?</b> If LM Studio, Ollama, Hugging Face, GPT4All or Jan already put Qwen
                3.8 27B, Qwen 3.5 or TranslateGemma on your PC, setup and <Where>Settings → Components</Where> show
                "Found in …" under that model with <b>Use it</b>. Or click <b>Use a file you already have…</b> and choose
                any GGUF model file. Murmur reads the file once to fingerprint it (a big model takes a minute or two),
                then uses it where it is, with nothing to download. Murmur only looks at those apps' model folders on
                this PC, and only at the start of each file. A different model works too, but Murmur is tuned for these,
                so notes, translation or Command Mode may be weaker.
              </>,
            ),
          ],
        },
        {
          id: "speech-models",
          title: "Choosing a speech model",
          blocks: [
            p(
              <>
                <Where>Settings → Speech engine</Where> lists every speech model you can use: Whisper in seven sizes (tiny,
                base, small, turbo compact, medium, large-v3 turbo and large-v3) and NVIDIA Parakeet, which only knows
                English and runs on the processor. Large-v3 turbo is the default.
              </>,
            ),
            p(
              <>
                Each row shows the download size and how much graphics memory the model uses while it's loaded (measured on
                an RTX 4090; other cards differ a little). A dot marks a model that's on this PC, and the one in use. Click{" "}
                <b>Download</b> to get a size, or <b>Use</b> to switch to one you already have. A size that's already on
                this PC, in Murmur's models folder or next to the model in use, is checked and used instead of being
                downloaded again.
              </>,
            ),
            p(
              <>
                To get disk space back, click the trash button on a size you no longer use. It goes to the Windows Recycle
                Bin, so you can still restore it. Murmur never removes the model in use or a file you chose yourself, and
                only does it on a drive of this PC. If Windows would delete the file for good instead (it's too big for
                the Recycle Bin, or the bin is off), it asks you first.
              </>,
            ),
            p(
              <>
                <b>Free graphics memory</b> unloads the speech engine after 5, 15, 30 or 60 minutes without use, so other
                programs can have the graphics card. It never unloads during a dictation, meeting, file transcription or
                download. The next time you dictate, use Command Mode, start a meeting or transcribe a file, Murmur loads it
                again, which takes a moment. It's off by default.
              </>,
            ),
          ],
        },
        {
          id: "tray",
          title: "Murmur in the tray",
          blocks: [
            p(
              <>
                Closing the window doesn't quit Murmur: it keeps running in the system tray so your shortcut keeps working.
                Click the tray icon to open the window again, or right-click it and choose <b>Quit Murmur</b>.
              </>,
            ),
          ],
        },
        {
          id: "credits",
          title: "Credits and licences",
          blocks: [
            p(
              "Murmur is free and open source under the MIT License. The engines and models it downloads come from other projects, each under its own licence:",
            ),
            table(
              [
                ["whisper.cpp and llama.cpp (engines)", "MIT"],
                ["OpenAI Whisper speech models", "MIT"],
                [
                  "NVIDIA Parakeet TDT 0.6B v2",
                  "CC-BY-4.0, by NVIDIA (creativecommons.org/licenses/by/4.0). Converted to ONNX int8 by the sherpa-onnx project.",
                ],
                ["Meeting models: Silero VAD, pyannote segmentation 3.0, 3D-Speaker CAM++", "MIT, MIT and Apache-2.0"],
                [
                  "TranslateGemma 4B",
                  "Gemma is provided under and subject to the Gemma Terms of Use found at ai.google.dev/gemma/terms (and the Prohibited Use Policy at ai.google.dev/gemma/prohibited_use_policy).",
                ],
                ["Qwen 3.8 27B, Qwen 3.5 9B and 4B", "Apache-2.0, by Alibaba Cloud (Qwen)"],
                ["FFmpeg (Gyan essentials build)", "GPL-3.0; runs as a separate program"],
                ["yt-dlp", "Unlicense"],
              ],
              ["Component", "Licence"],
            ),
            p(
              <>
                The full list, including the libraries built into Murmur itself and every licence text, is in{" "}
                <Path>THIRD_PARTY_NOTICES.md</Path> next to <Path>murmur.exe</Path> in Murmur's install folder.
              </>,
            ),
          ],
        },
      ],
    },
    {
      id: "dictation",
      title: "Dictation",
      icon: Mic,
      topics: [
        {
          id: "talk",
          title: "Talking to type",
          blocks: [
            keys(
              { keys: talk, text: "Hold, speak, and let go. Your words are typed where the cursor is." },
              { keys: talk, text: "Tap it quickly instead to go hands-free. Press it again when you're done." },
              { keys: ["Esc"], text: "Cancel while Murmur is listening. Nothing is typed." },
              ...(pasteLast
                ? [{ keys: pasteLast, text: "Type your last dictation again, if it was in the last 10 minutes." }]
                : []),
            ),
            p(
              <>
                Click into a text box first, then talk. A small pill shows that Murmur is listening and how loud you are.
                With <Where>Sounds</Where> on, a soft chime plays when listening starts and stops.
              </>,
            ),
            p(
              <>
                Pressing any other key while you hold the shortcut stops listening and throws the recording away.
              </>,
            ),
          ],
        },
        {
          id: "where-text-goes",
          title: "Where the text goes",
          blocks: [
            p(
              <>
                Murmur types by pasting: it puts the text on the clipboard, presses Ctrl+V for you, then puts back whatever you
                had copied before (text, images or files). Turn that off with <Where>Settings → Restore clipboard</Where>.
              </>,
            ),
            p(
              <>
                A space is added after each dictation so back-to-back ones don't run together (
                <Where>Settings → Add a space after each dictation</Where>). Every dictation is also saved in your history on
                Home.
              </>,
            ),
            p(
              <>
                If you only breathed or the recording was very short, Murmur says <b>Didn't catch that</b> and types nothing.
              </>,
            ),
          ],
        },
        {
          id: "paste-last",
          title: "Paste last dictation",
          blocks: [
            p(
              pasteLast ? (
                <>
                  Press <Kbd keys={pasteLast} /> to type your last dictation again, wherever the cursor is. Handy when it went
                  into the wrong window.
                </>
              ) : (
                <>Paste last dictation types your last dictation again, wherever the cursor is. It's turned off right now.</>
              ),
            ),
            p(
              <>
                It only works for dictations from the last 10 minutes, so an old one never turns up by accident. Change the
                keys or turn it off in <Where>Settings → Paste last dictation</Where>. If you give it the same keys as your
                dictation shortcut, it turns itself off.
              </>,
            ),
          ],
        },
        {
          id: "language",
          title: "Language",
          blocks: [
            p(
              <>
                Murmur detects the language you speak. If you always use the same one, pick it in{" "}
                <Where>Settings → Dictation → Language</Where>: that's a little faster and more accurate.
              </>,
            ),
          ],
        },
      ],
    },
    {
      id: "commands",
      title: "Spoken commands",
      icon: MessageSquareText,
      topics: [
        {
          id: "command-list",
          title: "What you can say",
          blocks: [
            p("Say these while dictating and Murmur carries them out instead of typing them:"),
            table(
              [
                [<Say>new line</Say>, "Starts a new line"],
                [<Say>new paragraph</Say>, "Leaves a blank line and starts a new paragraph"],
                [<Say>comma</Say>, ","],
                [
                  <>
                    <Say>period</Say> or <Say>full stop</Say>
                  </>,
                  ".",
                ],
                [<Say>question mark</Say>, "?"],
                [
                  <>
                    <Say>exclamation mark</Say> or <Say>exclamation point</Say>
                  </>,
                  "!",
                ],
                [<Say>colon</Say>, ":"],
                [<Say>semicolon</Say>, ";"],
                [<Say>scratch that</Say>, "Removes the sentence you just said"],
              ],
              ["Say", "You get"],
            ),
            p("After a full stop, question mark or exclamation mark, the next word starts with a capital letter."),
          ],
        },
        {
          id: "command-tips",
          title: "When a command is just a word",
          blocks: [
            p(
              <>
                <Say>Period</Say> and <Say>colon</Say> are everyday words too, so they only count when you pause right after
                them. "The Victorian period was…" stays as you said it.
              </>,
            ),
            p(
              <>
                After words like "the", "a", "my", "next" or "trial", commands are left as words: "a new line of products"
                and "the trial period" are typed normally.
              </>,
            ),
            p(
              <>
                Commands work without any cloud model, in dictation only (not in meeting transcripts). Turn them off in{" "}
                <Where>Settings → Spoken commands</Where>.
              </>,
            ),
          ],
        },
      ],
    },
    {
      id: "dictionary",
      title: "Dictionary",
      icon: BookA,
      topics: [
        {
          id: "words",
          title: "Words",
          blocks: [
            p(
              <>
                Add names, products and jargon you use often under <Where>Dictionary → Words</Where>. Murmur hands them to
                the speech model as a hint, so they're more likely to come out spelled your way. It's a hint, not a rule: for
                a word that keeps coming out wrong, add a replacement.
              </>,
            ),
          ],
        },
        {
          id: "replacements",
          title: "Replacements",
          blocks: [
            p(
              <>
                A replacement fixes a mistake the speech model keeps making: when it writes "git hub", Murmur writes "GitHub"
                instead. Replacements always apply, in dictation and in meeting transcripts. They match whole words,
                in any capitalisation, and the longest one wins.
              </>,
            ),
            p(
              <>
                The quickest way to make one: on Home, select the wrong word (up to four words) in a dictation and click{" "}
                <b>Always write as…</b>. Or add it under <Where>Dictionary → Replacements</Where>.
              </>,
            ),
          ],
        },
        {
          id: "snippets",
          title: "Snippets",
          blocks: [
            p(
              <>
                A snippet types saved text when you say its trigger: say <Say>insert my address</Say> and your address
                appears. Good for addresses, sign-offs and links you share often. Add them under{" "}
                <Where>Dictionary → Snippets</Where>.
              </>,
            ),
            list(
              "Pick a trigger of two or three words you wouldn't say otherwise. A one-word trigger fires whenever you say that word.",
              "Snippets are typed exactly as saved, even with polish on: no model rewrites them.",
              "They only fire when you actually said the trigger.",
              "They work in dictation, not in meetings.",
            ),
          ],
        },
        {
          id: "learning",
          title: "Learning from corrections",
          blocks: [
            p(
              <>
                When you retype a word Murmur just typed ("Kubernetis" → "Kubernetes"), it asks: <b>Always write Kubernetes instead of
                Kubernetis?</b> The question shows as a banner and on the Dictionary page. Click <b>Add</b> to make it a
                replacement, or <b>No thanks</b>, and it won't ask about that one again.
              </>,
            ),
            p("How it works, and what it leaves alone:"),
            list(
              "For one minute after a paste, while that window stays in front, Murmur reads back the text box it typed into, the way a screen reader does.",
              "It only counts small re-spellings you typed yourself, inside the words Murmur typed: up to three words, and only if they look alike. Grammar edits are ignored.",
              "It never reads password fields, terminals or password managers, and never learns anything with numbers, an @ or a web address.",
              "What it reads stays in memory for the comparison and is not saved anywhere.",
            ),
            p(
              <>
                Turn it off in <Where>Settings → Learn from corrections</Where>.
              </>,
            ),
          ],
        },
      ],
    },
    {
      id: "cleanup",
      title: "Cleanup & translation",
      icon: Sparkles,
      topics: [
        {
          id: "polish",
          title: "Polish (off by default)",
          blocks: [
            p(
              <>
                Polish cleans up each dictation before it's typed. Choose how much it may change in{" "}
                <Where>Settings → Dictation → Polish</Where>:
              </>,
            ),
            list(
              <>
                <b>Light</b> (the default for new users): adds punctuation and capital letters and removes "um" and "uh". Every other
                word stays exactly as you said it, in the same order.
              </>,
              <>
                <b>Full</b>: also removes other filler ("you know"), keeps only your self-corrections ("Tuesday, no,
                Wednesday" becomes "Wednesday"), turns spoken lists into lists and matches the tone of the app you're in.
              </>,
            ),
            p(
              <>
                Turn it on in <Where>Settings → Dictation → Polish</Where>, then choose where it runs:
              </>,
            ),
            list(
              <>
                <b>Local</b>: Qwen 3.5 9B on your GPU, the same model as Command Mode (a 5.7 GB download the first time).
                Usually adds a quarter of a second, about a second for a long paragraph. Nothing leaves this PC. The model
                loads when you start talking and unloads after it's been idle a while; while meeting notes are being
                written it steps aside and dictations are typed unpolished.
              </>,
              <>
                <b>{cloud}</b>: needs your own API key and adds about a second. See Privacy for exactly what is sent.
              </>,
            ),
            p(
              "If polish fails or doesn't answer, Murmur types what you said without it. It does the same when polish adds or drops too many words, so a model that gets carried away can't change what you meant.",
            ),
            p(
              <>
                Polished dictations are marked in your history; click <b>Polished · show original</b> to see what you
                actually said.
              </>,
            ),
          ],
        },
        {
          id: "translate-dictation",
          title: "Speak another language, type English",
          blocks: [
            p(
              <>
                Turn on <Where>Settings → Dictation → Translate to English</Where> and speak Japanese (or another language):
                Murmur types the English.
              </>,
            ),
            p(
              <>
                By default this runs on this PC with TranslateGemma (the Translation model component), so nothing leaves
                your computer. You can switch it to {cloud} under <Where>Settings → Meetings → Translation</Where>; that
                choice covers dictation and meetings. With polish on {cloud}, it polishes and translates in one step; with local polish, the translation is polished on this PC afterwards.
              </>,
            ),
            p("If the local translation fails, Murmur types what you said in the original language."),
          ],
        },
      ],
    },
    {
      id: "meetings",
      title: "Meetings",
      icon: Users,
      topics: [
        {
          id: "start-stop",
          title: "Starting and stopping",
          blocks: [
            steps(
              <>
                Open <b>Meetings</b>, type a title if you like, and click <b>Start recording</b>.
              </>,
              "Talk as usual. Lines appear a few seconds after someone finishes a sentence.",
              <>
                Click <b>Stop</b> when the meeting is over. Murmur sorts out who said what and writes notes.
              </>,
            ),
            p(
              <>
                It works with any call app (Zoom, Teams, Meet and the rest) because it records your mic and your computer's
                audio. Nobody joins the call. A red dot next to Meetings in the sidebar shows that a recording is running.
              </>,
            ),
            note("Laws and company rules may require everyone's consent. Tell people when a meeting is being transcribed."),
          ],
        },
        {
          id: "listen-to",
          title: "Choosing what to record",
          blocks: [
            p(
              <>
                The <b>Listen to</b> picker sets what Murmur records as the other side. <b>All computer audio</b> (the
                default) records whatever plays on your Windows default speakers or headphones. Pick an app, such as Teams
                or Zoom, to record only that app's sound, whichever speakers or headset it plays to.
              </>,
            ),
            p(
              <>
                The picker lists the apps playing sound right now. If your call app isn't listed, start the call and click
                the refresh button beside the picker. A web browser records all of its tabs.
              </>,
            ),
            p(
              <>
                Murmur remembers the app you picked last time and picks it again if it's playing. If it isn't, it uses{" "}
                <b>All computer audio</b>. Starting a meeting from the call prompt picks the call app for you, and remembers it too.
              </>,
            ),
            p(
              <>
                While recording, a chip shows what Murmur listens to for the other side. If the app closes, the chip says{" "}
                <b>Waiting for [app]…</b> and Murmur reconnects by itself when the app plays sound again. Your mic keeps
                recording meanwhile.
              </>,
            ),
            note(
              "Choosing an app needs Windows 10 version 2004 or later. On older versions the picker is hidden and All computer audio is used.",
            ),
          ],
        },
        {
          id: "who-is-who",
          title: "You and everyone else",
          blocks: [
            p(
              <>
                Your microphone is always <b>You</b>. The other people on the call are recorded from the source you chose
                under <b>Listen to</b> (by default, your default speakers or headphones) and labelled by voice: Speaker 1,
                Speaker 2, and so on. The two level meters at the top show both sides.
              </>,
            ),
            p(
              <>
                While someone on the other side is mid-sentence, a grey draft of what they've said so far updates every
                second and a half. It's replaced by the final line when they pause.
              </>,
            ),
            p(
              "If you use speakers rather than a headset, your mic also hears the other side. Murmur drops your lines that repeat what was just said remotely, but a headset gives the cleanest result.",
            ),
          ],
        },
        {
          id: "meeting-translation",
          title: "Translation",
          blocks: [
            p(
              <>
                Turn on <Where>Settings → Meetings → Translate to English</Where> and every line in another language gets an
                English translation underneath. It runs on this PC by default (TranslateGemma). For meetings held in Japanese,
                set <Where>Meeting language</Where> to Japanese: that's more accurate than detecting.
              </>,
            ),
          ],
        },
        {
          id: "mixed-languages",
          title: "You speak English, they speak Japanese",
          blocks: [
            p(
              <>
                <Where>Meeting language</Where> is what the others speak; <Where>Your language</Where>, right under it, is what
                you speak into the mic. Set Meeting language to Japanese and Your language to English, and turn on Translate
                to English: their lines get an English translation underneath, and yours stay as you said them.
              </>,
            ),
            p("Left at \"Same as meeting\", your mic uses the meeting language too."),
          ],
        },
        {
          id: "speakers",
          title: "Fixing who said what",
          blocks: [
            p(
              <>
                Click a speaker's name in the transcript. <b>Who's speaking?</b> opens:
              </>,
            ),
            list(
              <>
                <b>This line</b> or <b>These N lines</b> changes only that part of the conversation.
              </>,
              <>
                <b>All N lines</b> renames that speaker everywhere, including lines still to come. Name someone once and
                every line follows.
              </>,
              <>
                Pick a name from the list, or type a new one. Picking someone who's already there under <b>All N lines</b>{" "}
                merges the two into one person.
              </>,
              <>
                To move a single line, use the person button at the end of that line.
              </>,
            ),
            p("You is always your microphone, so it can't be renamed everywhere."),
          ],
        },
        {
          id: "remembered-voices",
          title: "Remembered voices",
          blocks: [
            p(
              <>
                Once you name someone, Murmur learns their voice. In later meetings and transcribed files it names them
                for you: during the meeting once they've said a few sentences, or when it sorts out speakers at the end.
                A name Murmur filled in this way has a small sound-wave mark next to it.
              </>,
            ),
            list(
              <>
                <b>Wrong person?</b> Click the name and pick or type the right one under <b>All N lines</b>. Murmur
                relearns that meeting, so the mistake doesn't stick.
              </>,
              <>
                Murmur learns only from names you gave. Names it filled in itself teach it nothing until you change them.
              </>,
              <>
                Two people never get the same name in one meeting. When two voices sound like the same person, the
                closer one gets the name.
              </>,
              <>
                Your own voice (<b>You</b>) is never learned.
              </>,
            ),
            p(
              <>
                <Where>Settings → Remembered voices</Where> lists everyone Murmur knows. <b>Rename</b> fixes a spelling
                (renaming "Organiser" to "Organizer" merges the two), and <b>Forget</b> deletes a voice. Meetings it was learned
                from won't teach it again; naming the person in a new meeting starts over. Turn <b>Remember voices</b> off
                to stop learning and recognising.
              </>,
            ),
            note(
              "A voice print is a short list of numbers that describes how someone sounds, not a recording. Prints are kept in Murmur's database on this PC and never leave it. People who sound alike, or a bad line (a call that cuts out), can still fool it; check the names after an important meeting.",
            ),
          ],
        },
        {
          id: "edit-lines",
          title: "Editing the transcript",
          blocks: [
            p(
              <>
                Click a line to fix its text. <Kbd keys={["Enter"]} /> saves, <Kbd keys={["Esc"]} /> cancels. Selecting
                text with the mouse doesn't open the editor, so you can still copy. If the meeting is being translated, the
                line is translated again.
              </>,
            ),
            p(
              <>
                After every change an <b>Undo</b> bar appears at the bottom for 10 seconds. This works while recording and
                in saved meetings.
              </>,
            ),
          ],
        },
        {
          id: "what-did-i-miss",
          title: "What did I miss?",
          blocks: [
            p(
              <>
                While recording, click <b>What did I miss?</b> for a short recap of the last 2, 3, 5 or 10 minutes, written
                by {cloud}.
              </>,
            ),
            p(
              <>
                This is the one meeting feature that always uses the cloud, so it asks first. The panel says what will be
                sent, and nothing leaves this PC until you click <b>Send to {cloud}</b>. It asks again each time you open it.
                It needs an API key.
              </>,
            ),
          ],
        },
        {
          id: "notes",
          title: "Notes",
          blocks: [
            p(
              <>
                When you stop, Murmur re-checks who said what and then writes notes: topics, decisions and next steps. By
                default the notes are written on this PC by the Notes model. A checklist shows each step:
              </>,
            ),
            list(
              "Separating speakers",
              "Loading the notes model",
              "Reading the transcript, with a percentage",
              "Writing the notes, with a live preview and word count",
            ),
            p(
              <>
                You can keep using Murmur meanwhile, or click <b>Skip notes</b>. If a step runs long you'll see{" "}
                <b>Taking longer than usual…</b>. To have {cloud} write notes instead (faster, and no 17 GB model), switch{" "}
                <Where>Settings → Meetings → Notes</Where> to {cloud}.
              </>,
            ),
            p(
              <>
                <b>If the notes model isn't installed</b>, Murmur doesn't quietly use the cloud. It stops, keeps any notes
                you already have, and offers <b>Use {cloud} this time</b>. Click it only if you're happy to send that
                transcript, or download the Notes model in <Where>Settings → Components</Where>.
              </>,
            ),
          ],
        },
        {
          id: "saved-meetings",
          title: "Saved meetings",
          blocks: [
            p(
              <>
                Open a meeting from the list to see its <b>Notes</b> and <b>Transcript</b>. Click the title to rename it.
                From there you can copy the notes, write or regenerate them, and delete the meeting.
              </>,
            ),
            p(
              <>
                If you edit the transcript after the notes were written, you'll see{" "}
                <b>The transcript changed after these notes were written</b> with a <b>Regenerate</b> button.
              </>,
            ),
            p(
              <>
                Each meeting's audio is kept in the recordings folder (<Where>Settings → Meetings → Recordings folder</Where>
                ) until you delete the meeting. Deleting a meeting deletes its audio too.
              </>,
            ),
          ],
        },
        {
          id: "call-detection",
          title: "Call detection",
          blocks: [
            p(
              <>
                When Zoom, Teams or another app has been using your microphone for a few seconds, Murmur shows a banner:{" "}
                <b>[App] is using your microphone</b>, with <b>Transcribe this call</b>. Clicking it starts a meeting named
                after the app. Dismiss it to ignore that call. Nothing is recorded until you click.
              </>,
            ),
            p(
              <>
                The banner doesn't appear while a meeting is already recording. Turn it off in{" "}
                <Where>Settings → Meetings → Offer to transcribe calls</Where>.
              </>,
            ),
          ],
        },
        {
          id: "calendar",
          title: "Calendar",
          blocks: [
            p(
              <>
                Link your Outlook calendar and Murmur knows which meeting you're in. When you start a recording (or click{" "}
                <b>Transcribe this call</b>), the meeting that's on now, or starts within 10 minutes, is used:
              </>,
            ),
            list(
              <>
                <b>Title:</b> the meeting is named after it, unless you typed a title.
              </>,
              <>
                <b>Spelling hints:</b> its subject, the people invited and the start of its description are given to the
                speech engine along with your own "What's it about?" topic, so names and jargon come out right (Whisper only).
              </>,
              <>
                <b>Speaker names:</b> the people invited are offered in <b>Who's speaking?</b>, under Invited.
              </>,
            ),
            p(
              <>
                The Meetings page shows the meeting it will use, e.g. <b>Now: Weekly sync · until 3:30 PM</b>. All-day events
                and cancelled meetings are skipped; when two meetings overlap, the one that fills more of the next half hour wins.
                Transcribing a file never uses the calendar.
              </>,
            ),
            p(<b>Getting the link (Outlook on the web)</b>),
            steps(
              <>
                Open Outlook on the web (<Path>outlook.office.com</Path>) and click the gear to open Settings.
              </>,
              <>
                Go to <Where>Calendar → Shared calendars</Where>.
              </>,
              <>
                Under <b>Publish a calendar</b>, pick your calendar and <b>Can view all details</b> (sometimes called Full
                details), then click <b>Publish</b>.
              </>,
              <>
                Two links appear. Click the <b>ICS</b> link, choose <b>Copy link</b>, and paste it in{" "}
                <Where>Settings → Meetings → Calendar</Where>, then click <b>Connect</b>.
              </>,
            ),
            note(
              <>
                Anyone who has the link can read your calendar, so Murmur stores it encrypted like your API keys and only shows its
                start. To cut the link off, choose <b>Unpublish</b> in the same Outlook settings. Some work accounts have
                publishing turned off by their IT admin: if there's no "Publish a calendar" section, ask them. Outlook doesn't
                always include the invited people in published calendars; then only the title and description are used.
              </>,
            ),
            p(
              <>
                Murmur reads the calendar when you connect it, when you click the refresh button next to it, and every 15 minutes
                while it runs. <b>Remove</b> deletes the link and forgets the meetings it read.
              </>,
            ),
          ],
        },
      ],
    },
    {
      id: "command-mode",
      title: "Command Mode",
      icon: WandSparkles,
      topics: [
        {
          id: "command-mode-use",
          title: "Rewrite selected text by voice",
          blocks: [
            p(
              <>
                Select text in any app, hold {commandKeys} and say what to change, then let go. Murmur replaces the selection
                with the result. Things to try: "make this shorter", "fix the grammar", "turn this into bullet points",
                "translate to Japanese".
              </>,
            ),
            steps(
              <>
                Turn it on in <Where>Settings → Command Mode</Where> and download the <b>Command model</b> there (about 5.7
                GB, once).
              </>,
              <>Select some text, for example a paragraph in an email.</>,
              <>
                Hold {commandKeys}, say your instruction, and let go. The pill says <b>Rewriting…</b> while it works.
              </>,
            ),
            list(
              <>
                <b>Nothing selected?</b> Murmur writes new text at the cursor instead ("write a polite reply saying I'll be
                late").
              </>,
              <>
                <b>Changed your mind?</b> Press Ctrl+Z in the app: the rewrite was pasted, so it undoes like any paste. The
                original is also kept in History under "show original".
              </>,
              <>Hold the keys while you speak; a quick tap does nothing.</>,
              <>It never runs in terminals or password managers.</>,
            ),
            note(
              <>
                It runs on this PC. The model stays loaded while Command Mode is on and unloads after a few idle minutes
                (you can change that), and it makes room when meeting notes are being written. It only uses {cloud} if you
                choose that in <Where>Settings → Command Mode</Where>; if the local model is missing it stops and tells you,
                and nothing is sent.
              </>,
            ),
          ],
        },
      ],
    },
    {
      id: "search-export",
      title: "Search, playback & export",
      icon: FileSearch,
      topics: [
        {
          id: "search",
          title: "Search",
          blocks: [
            p(
              <>
                <b>Search everything:</b> click <Where>Search</Where> at the top of the sidebar, or press <Kbd keys={["Ctrl", "K"]} />{" "}
                anywhere in Murmur. One box looks through settings, Help and Privacy, your Dictionary (words, replacements and
                snippets), every meeting (titles, notes and transcripts) and your dictation history. Results are grouped by
                where they are; type a page's name ("Meetings") to jump straight there.
              </>,
            ),
            keys(
              { keys: ["↑", "↓"], text: "Move through the results." },
              { keys: ["Enter"], text: "Open the result: the setting, topic, word, meeting line or dictation is shown and briefly lit up." },
              { keys: ["Esc"], text: "Close the search and go back to where you were." },
            ),
            p(<>Each page still has its own search box too:</>),
            list(
              <>
                <b>Meetings:</b> type in the search box at the top of the Meetings page (or press Ctrl+F there). It looks
                through titles, notes and every transcript. Click a result to open that meeting at the matching line.
              </>,
              <>
                <b>Inside a meeting:</b> press Ctrl+F on the meeting page. Enter jumps to the next match, Shift+Enter to the
                previous one, Esc closes the find bar.
              </>,
              <>
                <b>Dictation history:</b> use the search box above History on the Home page.
              </>,
            ),
          ],
        },
        {
          id: "playback",
          title: "Listen to a meeting",
          blocks: [
            p(
              <>
                A player sits at the bottom of a meeting's page, with both sides of the call mixed together. To hear a
                particular moment, hover a line and click its time: playback starts there. Meetings whose recording was
                deleted or moved have no player.
              </>,
            ),
          ],
        },
        {
          id: "export",
          title: "Export or copy",
          blocks: [
            p(<>On a meeting's page, use the export button to save it as:</>),
            table(
              [
                ["Markdown", "Title, date, notes and the full transcript with times and speakers."],
                ["Plain text", "The same, without formatting."],
                ["Subtitles (SRT or VTT)", "The transcript as captions, to play with the recording in a video player."],
                ["Recording (WAV)", "The meeting's audio, your mic and everyone else mixed as in playback. Full quality, about 115 MB an hour."],
                [
                  "Recording (MP3)",
                  "The same audio at about a quarter of the size (29 MB an hour). Needs the Video & audio decoder from Settings → Components.",
                ],
              ],
              ["Format", "What you get"],
            ),
            p(
              <>
                The recording choices appear when the meeting still has its audio (it's kept until you delete the meeting). Copy
                transcript puts the whole transcript on the clipboard instead.
              </>,
            ),
          ],
        },
      ],
    },
    {
      id: "transcribe-file",
      title: "Transcribe a file or link",
      icon: FileAudio,
      topics: [
        {
          id: "transcribe-file-use",
          title: "Audio or video files",
          blocks: [
            p(
              <>
                Turn a recording you already have into a meeting with a transcript, speakers and notes: a voice memo, a
                recorded call, a video.
              </>,
            ),
            steps(
              <>
                On the Meetings page, click <b>Choose file…</b> (under Transcribe a file or link) and pick the file, or drag
                the file onto the page.
              </>,
              <>
                Watch the progress: reading the file, transcribing (with a percentage), separating speakers, writing notes.
              </>,
              <>The meeting opens when it's done, named after the file.</>,
            ),
            list(
              <>
                <b>WAV</b> files work straight away. <b>MP3, M4A, MP4, MOV, MKV, WebM</b> and most other audio and video need
                the free <b>Video & audio decoder</b> (115 MB). Murmur offers to download it the first time; nothing
                downloads until you click.
              </>,
              <>Cancel while it's transcribing and the half-done meeting is removed. Skip notes later and the transcript stays.</>,
              <>A file can't be transcribed during a live meeting, and a meeting can't start while a file is being transcribed.</>,
              <>Notes follow the same rules as meetings: on this PC unless you chose the cloud, and never sent without asking.</>,
            ),
          ],
        },
        {
          id: "transcribe-link",
          title: "YouTube and other links",
          blocks: [
            p(
              <>
                Transcribe a talk, lecture or interview straight from its web page: YouTube, Vimeo and the many other video
                and audio sites the free <b>yt-dlp</b> tool knows.
              </>,
            ),
            steps(
              <>
                Copy the video's address from your browser. On the Meetings page, click <b>Paste link…</b>, paste it and
                click <b>Transcribe</b>. Or press Ctrl+V anywhere on the Meetings page (outside a text box) and the link field
                opens with it.
              </>,
              <>Watch the progress: downloading the sound (with a percentage), then the same steps as a file.</>,
              <>The meeting opens when it's done, named after the video, with its address under the title.</>,
            ),
            list(
              <>
                The first time, Murmur offers to download the <b>Link reader</b> (yt-dlp, 18 MB) and, if you don't have it
                yet, the <b>Video & audio decoder</b> (115 MB). Nothing downloads until you click.
              </>,
              <>
                Only the sound is downloaded, into that meeting's folder, and it's deleted once it's been read. The meeting
                keeps its own recording for playback, like a transcribed file.
              </>,
              <>
                Public videos only: Murmur doesn't sign in to sites or use your browser's cookies, so private, members-only
                and age-restricted videos can't be transcribed. Live streams can be once they've ended.
              </>,
              <>
                Sites change often, and an old link reader can stop working with them. When Murmur comes with a newer one,{" "}
                <Where>Settings → Components</Where> shows <b>Update available</b> next to the Link reader.
              </>,
              <>Only transcribe videos you're allowed to use.</>,
            ),
          ],
        },
        {
          id: "parakeet",
          title: "Faster English transcripts (Parakeet)",
          blocks: [
            p(
              <>
                For meetings and files in English you can switch the speech engine to <b>Parakeet</b> in{" "}
                <Where>Settings → Meetings → English speech engine</Where> (it appears when the meeting language or
                your language is English). Parakeet is faster, writes what was said word for word and doesn't invent names, but it only knows
                English and can't use your Dictionary words as hints. It needs the <b>English speech model</b> (482 MB) from{" "}
                <Where>Settings → Components</Where>.
              </>,
            ),
            p(
              <>
                Dictation can use Parakeet too: pick it in the speech model list in <Where>Settings → Speech engine</Where>. On a PC without a
                fast NVIDIA graphics card it's several times quicker than Whisper. It's used when your dictation language is
                English or Detect automatically; for other languages Whisper still does the work.
              </>,
            ),
          ],
        },
      ],
    },
    {
      id: "history",
      title: "History",
      icon: History,
      topics: [
        {
          id: "home",
          title: "Your dictations on Home",
          blocks: [
            p(
              <>
                Home lists your recent dictations by day, with the app you dictated into, the word count and how long Murmur
                took. Use the buttons beside each one to copy or delete it.
              </>,
            ),
            list(
              <>
                <b>Polished · show original</b> switches a polished dictation to what you actually said.
              </>,
              <>
                Select a few words and click <b>Always write as…</b> to make a replacement.
              </>,
              "The tiles at the top show words today, total words, your speaking pace and Murmur's average turnaround.",
            ),
            p("History is stored only on this PC."),
          ],
        },
      ],
    },
    {
      id: "settings",
      title: "Settings overview",
      icon: Settings,
      topics: [
        {
          id: "settings-tour",
          title: "What's where",
          blocks: [
            table([
              [<b>Dictation</b>, "Shortcut, language, translate to English, polish (this PC or the cloud), spoken commands, paste last dictation, learn from corrections."],
              [<b>Meetings</b>, "Meeting language, translation and who does it (this PC or the cloud), notes engine, recordings folder, call detection."],
              [<b>Cloud AI</b>, "Which provider (Claude, ChatGPT or Gemini), your API key and the model."],
              [<b>Behavior</b>, "Sounds, the space after each dictation, restoring the clipboard."],
              [<b>Components</b>, "What's installed, downloads, the components folder, and setup again."],
              [<b>Speech engine</b>, "This PC, whether the speech engine is running (with a restart button), the speech model list (Whisper in seven sizes, or Parakeet), Free graphics memory, and Test speed."],
              [<b>Advanced paths</b>, "Where each engine and model file is. Filled in for you when a component installs."],
              [<b>Start fresh</b>, "Erase everything Murmur keeps and start over from setup (see Troubleshooting → Starting over)."],
            ]),
            p("Changes save on their own; a small Saved message confirms it."),
          ],
        },
      ],
    },
    {
      id: "troubleshooting",
      title: "Troubleshooting",
      icon: Wrench,
      topics: [
        {
          id: "shortcut",
          title: "The shortcut does nothing",
          blocks: [
            list(
              <>
                Another app may use the same keys. {talkKeys} can clash with PowerToys, virtual-desktop tools or another
                dictation app. Pick different keys in <Where>Settings → Dictation → Shortcut</Where> (Right Alt or Right
                Ctrl work well) or change the other app.
              </>,
              <>
                Check the chip on Home. It should say <b>Ready · on-device</b>. If it says <b>Engine offline</b>, use the
                restart button in <Where>Settings → Speech engine</Where>.
              </>,
              "Make sure Murmur is still running in the tray. Closing the window keeps it running, but Quit Murmur stops it.",
            ),
          ],
        },
        {
          id: "no-sound",
          title: "Murmur doesn't hear me",
          blocks: [
            list(
              <>
                Murmur uses your Windows default microphone. Check which one that is in Windows' Sound settings.
              </>,
              <>
                In Windows Settings → Privacy &amp; security → Microphone, <b>Let desktop apps access your microphone</b>{" "}
                must be on.
              </>,
            ),
          ],
        },
        {
          id: "no-other-side",
          title: "Murmur only hears me in a call",
          blocks: [
            p(
              <>
                By default Murmur records whatever plays on your <b>default</b> speakers or headphones. If your call app
                plays to a different headset, the "Them" meter stays flat and only your lines appear. In{" "}
                <Where>Meetings → Listen to</Where>, pick that app (for example <b>Teams</b>) and start the recording. Picking
                an app works whatever device it plays to.
              </>,
            ),
          ],
        },
        {
          id: "slow-first",
          title: "The first use is slow",
          blocks: [
            p(
              <>
                Models have to load into memory before they can work. The speech model loads when Murmur starts. The
                translator loads the first time it's needed, and the notes model only while it writes notes, so the first
                translation and every set of local notes take longer to start. After that, dictation usually takes a
                fraction of a second on an NVIDIA graphics card, and one to three seconds without one.
              </>,
            ),
          ],
        },
        {
          id: "notes-missing",
          title: "Notes stopped: the notes model is missing",
          blocks: [
            p(
              <>
                Notes are set to run on this PC, but the Notes model isn't installed. Murmur never switches to the cloud on
                its own, so it stops and asks. Download the Notes model in <Where>Settings → Components</Where> (about 17.6 GB,
                and it needs a graphics card with about 17 GB of memory), click <b>Use {cloud} this time</b>, or switch{" "}
                <Where>Settings → Meetings → Notes</Where> to {cloud}.
              </>,
            ),
          ],
        },
        {
          id: "engine-error",
          title: "The speech engine won't start",
          blocks: [
            p(
              <>
                On an NVIDIA PC the speech engine needs a graphics driver from version 551 or newer. Update the driver, then
                restart the engine in <Where>Settings → Speech engine</Where>. Until then Murmur can dictate on the processor:
                it switches to the <b>Backup speech engine</b> by itself when that's installed, or{" "}
                <Where>Settings → Speech engine</Where> offers to download it (9 MB). If a component shows an error in{" "}
                <Where>Settings → Components</Where>, click <b>Retry</b>.
              </>,
            ),
          ],
        },
        {
          id: "paste-last-empty",
          title: "Paste last says there's nothing to paste",
          blocks: [
            p(
              "It only pastes dictations from the last 10 minutes. Older ones are still in your history on Home, where you can copy them.",
            ),
          ],
        },
        {
          id: "start-over",
          title: "Starting over",
          blocks: [
            p(
              <>
                <Where>Settings → Start fresh → Erase everything…</Where> deletes everything Murmur keeps about you and restarts
                into first-run setup, as if you'd just installed it:
              </>,
            ),
            list(
              "Settings: your shortcuts, Dictionary words, replacements and snippets.",
              "API keys and the calendar link.",
              "Your dictation history.",
              "Every meeting, with its transcript, notes and recordings.",
              "Remembered voices.",
            ),
            p(
              <>
                <b>Keep downloaded models</b> is ticked to begin with, so the speech engine and models stay and setup finds them
                ready. Untick it to delete what Murmur downloaded into its components folder too. Model files from other apps
                (LM Studio, Ollama, Hugging Face) that you chose to use are never touched, and neither is anything else in your
                folders: Murmur deletes only the files it wrote, and a Recordings or components folder you picked is removed only
                if nothing else is left in it.
              </>,
            ),
            p(
              "Murmur asks twice, because it can't be undone. It won't start while a meeting is being recorded or wrapped up, a file or link is being transcribed, or downloads are running; it tells you what to stop first. Some files are in use while Murmur runs, so they're deleted as it starts again.",
            ),
            note(
              <>
                Uninstalling Murmur on its own keeps your data, so a reinstall picks up where you left off. To remove it, use
                Start fresh before you uninstall, or delete <Path>%APPDATA%\com.joeraasch.murmur</Path>,{" "}
                <Path>%LOCALAPPDATA%\com.joeraasch.murmur</Path> and <Path>%LOCALAPPDATA%\Murmur</Path> yourself afterwards
                (plus your Recordings or components folder if you chose your own).
              </>,
            ),
          ],
        },
        {
          id: "report",
          title: "Reporting a problem or suggesting a feature",
          blocks: [
            p(
              <>
                At the bottom of this page, <b>Report a problem</b> and <b>Suggest a feature</b> open a short form on GitHub in
                your browser. A problem report starts with your Murmur version, Windows version and type of PC filled in, so
                there's less to type. Nothing is sent until you submit the form there, and you'll need a free GitHub account.
              </>,
            ),
            note("Reports are public. Leave out transcripts, people's names, API keys and anything else private."),
          ],
        },
      ],
    },
  ];
}

// ---------- Privacy ----------

export function privacySections({ cloud }: HelpContext): Section[] {
  return [
    {
      id: "privacy-summary",
      title: "In short",
      icon: ShieldCheck,
      topics: [
        {
          id: "rule",
          title: "Nothing goes to the cloud on its own",
          blocks: [
            p(
              <>
                Speech recognition, spoken commands, replacements, snippets, local translation, speaker separation and local
                notes all run on this PC. Murmur only goes online when you download components, and when you use a cloud
                feature you turned on or approved.
              </>,
            ),
            p(
              <>
                When something set to run locally can't (say, the notes model is missing), Murmur stops and asks. It never
                falls back to the cloud by itself.
              </>,
            ),
            p("There are no accounts, no analytics, no crash reports and no update checks."),
          ],
        },
      ],
    },
    {
      id: "privacy-network",
      title: "What goes online",
      icon: Network,
      topics: [
        {
          id: "downloads",
          title: "Component downloads",
          blocks: [
            p(
              <>
                Only when you click Download, in setup or in <Where>Settings → Components</Where>. Files come from the
                projects' official releases:
              </>,
            ),
            table(
              [
                [
                  <Path>github.com</Path>,
                  "Speech engine (whisper.cpp), language model engine (llama.cpp), meeting models (sherpa-onnx), video & audio decoder (FFmpeg), link reader (yt-dlp)",
                ],
                [<Path>huggingface.co</Path>, "Speech model, translation model, notes model"],
              ],
              ["Site", "What"],
            ),
            p(
              "Both sites hand the actual file over to their download servers. Murmur only follows secure (https) links, and checks every file against a SHA-256 fingerprint built into Murmur. A file that doesn't match is thrown away. The request carries nothing about you. Murmur uses your Windows proxy settings for this and its other internet requests.",
            ),
            p(
              "Files picked from a folder you already have are checked the same way. Engines and meeting models are copied into a private folder only you can change; big models on a network share are copied too, and ones used where they are get checked again if they ever change.",
            ),
          ],
        },
        {
          id: "links",
          title: "Transcribing a link",
          blocks: [
            p(
              <>
                Only when you paste a link and click Transcribe. The link reader (yt-dlp) then opens that page and downloads
                its sound straight from the site, much as your browser would, so the site sees your internet address and the
                video you asked for. It doesn't sign in or read your browser's cookies, and Murmur turns off its settings
                files, plugins and cache.
              </>,
            ),
            p(
              "The sound is saved in that meeting's folder, transcribed on this PC, and deleted once it's been read. The meeting keeps the page's address. Links to this PC or to local network addresses typed as numbers (like 192.168.x.x) are refused; site names are looked up by the link reader.",
            ),
          ],
        },
        {
          id: "cloud-calls",
          title: "Cloud AI, only when you use it",
          blocks: [
            p(
              <>
                Requests go only to the provider you chose ({cloud} right now), with your own API key:{" "}
                <Path>api.anthropic.com</Path> for Claude, <Path>api.openai.com</Path> for ChatGPT, or{" "}
                <Path>generativelanguage.googleapis.com</Path> for Gemini.
              </>,
            ),
            table(
              [
                [
                  <b>Polish</b>,
                  "When you turn it on and set it to the cloud (local polish sends nothing). Each dictation's text, the name of the app you're dictating into, your dictionary words and short replacement spellings (not ones with numbers or @), and your snippet triggers (not the snippet text).",
                ],
                [<b>Dictation translation</b>, "When Translate to English is on and Translation is set to the cloud. The same as polish."],
                [
                  <b>Meeting translation</b>,
                  "When it's on and set to the cloud. Each line to translate, with up to six earlier lines for context. A line you edit is sent again to re-translate it.",
                ],
                [<b>Notes</b>, "When Notes is set to the cloud. The whole transcript, with speaker names, times and any translations."],
                [
                  <b>Use {cloud} this time</b>,
                  "Only when you click it, after local notes couldn't run. The whole transcript of that one meeting.",
                ],
                [
                  <b>What did I miss?</b>,
                  "Only after you click Send. The last 2 to 10 minutes of the transcript, as you chose.",
                ],
                [
                  <b>Model list</b>,
                  "When you open Settings with a key saved, Murmur asks the provider which models your key can use, for the Model list. Only the key is sent.",
                ],
              ],
              ["Feature", "When, and what's sent"],
            ),
            p(
              "Your audio is never sent anywhere: only text. What the provider does with it is covered by their own data policy. With a free Gemini key, Google may use what you send to improve its products and people may review it; a paid (billing) key doesn't. Murmur never follows a redirect with your key, so it only ever goes to the provider's own address.",
            ),
          ],
        },
        {
          id: "calendar-feed",
          title: "Your calendar, when you link it",
          blocks: [
            p(
              <>
                With a calendar link saved (<Where>Settings → Meetings → Calendar</Where>), Murmur downloads that calendar from
                Outlook (<Path>outlook.office365.com</Path>, or whatever site the link points to) when you connect it, when you
                click refresh, and every 15 minutes while it runs. Nothing is sent but the request for the link itself. The
                meetings it reads stay in memory; only the title and invited names of the meeting you record are saved with
                that meeting. Without a link, Murmur never contacts a calendar.
              </>,
            ),
          ],
        },
        {
          id: "problem-reports",
          title: "Problem reports, when you send one",
          blocks: [
            p(
              <>
                <b>Report a problem</b> (bottom of Help) opens a GitHub form in your browser with these lines filled in: the
                Murmur version, the Windows version, the graphics card and memory, the type of PC, and whether dictation uses
                Whisper (with the model's file name) or Parakeet. No transcripts, dictation, names, folders or keys. Murmur
                itself sends nothing; the form reaches GitHub, publicly, only if you submit it.
              </>,
            ),
          ],
        },
      ],
    },
    {
      id: "privacy-local",
      title: "Helpers on this PC",
      icon: Server,
      topics: [
        {
          id: "local-servers",
          title: "Speech and translation servers",
          blocks: [
            p(
              <>
                The speech engine (whisper-server) and the translator (llama-server) run as small servers inside Murmur. They
                listen only on <Path>127.0.0.1</Path>, which other computers can't reach, and each launch gets a new random
                secret, so even web pages open in your browser can't use them. They stop when Murmur quits.
              </>,
            ),
          ],
        },
        {
          id: "screen-reading",
          title: "Reading back what Murmur typed",
          blocks: [
            p(
              "Learning from corrections reads the text box Murmur just typed into, for one minute, never in password fields, terminals or password managers. What it reads stays in memory and is never saved or sent. (VS Code's built-in terminal looks like the editor to Windows, so it's treated as the editor.)",
            ),
          ],
        },
        {
          id: "clipboard",
          title: "The clipboard",
          blocks: [
            p(
              "Murmur types by pasting: it puts the text on the clipboard, presses Ctrl+V, and then puts back what you had copied. Its own text and what it puts back are marked so Windows clipboard history (Win+V), cloud clipboard sync and clipboard tools skip them. If what you had copied came from a password manager, Murmur leaves the clipboard empty instead of putting the password back, so the password manager can still clear it on time.",
            ),
            p(
              "Pasting into a terminal never includes a line break (it would run the command): line breaks become spaces.",
            ),
            p(
              "Command Mode reads your selection through Windows accessibility first. Only apps that don't support that get a Ctrl+C; Murmur restores the clipboard right after, but if Win+V clipboard history is on, Windows may already have kept that copy. History keeps your spoken instruction and the result, never the text you selected.",
            ),
          ],
        },
        {
          id: "voice-prints",
          title: "Remembered voices",
          blocks: [
            p(
              "When you name a speaker in a meeting, Murmur keeps a voice print of that person (numbers describing how they sound, worked out on this PC from the meeting's recording) in its database, so it can name them in later meetings. Voice prints are never sent anywhere. Settings → Remembered voices lists them; Forget deletes one, and turning Remember voices off stops learning new ones.",
            ),
          ],
        },
      ],
    },
    {
      id: "privacy-keys",
      title: "Your API keys",
      icon: KeyRound,
      topics: [
        {
          id: "keys-encrypted",
          title: "Encrypted for your Windows account",
          blocks: [
            p(
              <>
                API keys are encrypted with Windows' own data protection (DPAPI), so only your Windows account on this PC can
                read them. They're kept in <Path>api-keys.bin</Path>, not in the settings file, and Murmur's window only
                ever shows the last four characters. Each key is sent only to its own provider. Your calendar link is kept
                the same way, and the window only shows its site and last four characters.
              </>,
            ),
          ],
        },
      ],
    },
    {
      id: "privacy-storage",
      title: "Where your data is",
      icon: HardDrive,
      topics: [
        {
          id: "storage-table",
          title: "On this PC",
          blocks: [
            table(
              [
                ["Settings, dictionary, replacements, snippets", <Path>%APPDATA%\com.joeraasch.murmur\settings.json</Path>],
                ["API keys and calendar link (encrypted)", <Path>%APPDATA%\com.joeraasch.murmur\api-keys.bin</Path>],
                [
                  "Dictation history, meetings, transcripts, notes and voice prints",
                  <Path>%LOCALAPPDATA%\com.joeraasch.murmur\murmur.sqlite</Path>,
                ],
                [
                  "Meeting audio",
                  <>
                    <Path>%LOCALAPPDATA%\Murmur\meetings</Path> by default (Settings → Meetings → Recordings folder)
                  </>,
                ],
                ["Engines and models", "The components folder you chose in setup"],
              ],
              ["What", "Where"],
            ),
            p(
              "Deleting a dictation or a meeting removes it from the database; deleting a meeting also deletes its audio. Voices learned from a deleted meeting stay remembered until you Forget them in Settings. Uninstalling Murmur leaves these files, so a reinstall keeps your history.",
            ),
            p(
              "Settings → Start fresh erases all of it at once (keeping the downloaded models unless you untick that) and restarts into setup. Model files from other apps are never touched.",
            ),
            p(
              "The database stays on this PC rather than in your roaming Windows profile. Older versions kept it in %APPDATA%; Murmur copies it over once, checks the copy, and renames the old file to murmur.sqlite.moved-to-local instead of deleting it. If your API key file can't be read (say, it came from another PC), Murmur keeps it as api-keys.bin.unreadable-… rather than overwriting it.",
            ),
          ],
        },
      ],
    },
  ];
}
