# Murmur

A Windows dictation and meeting-transcription app. This glossary covers the words used for meetings and the audio they record.

## Meetings

**Meeting**:
A recording of a conversation, transcribed live from two streams: **Me** and **Them**.
_Avoid_: Call, session (a call is what a **Call app** holds; a meeting is what Murmur records)

**Me**:
The stream of the user's own voice, taken from their microphone.
_Avoid_: Mic stream, local

**Them**:
The stream of everyone else in the **Meeting**, taken from the computer's sound, as chosen by the **Them source**.
_Avoid_: Remote, loopback, system audio

**Them source**:
Where **Them** is recorded from: either **All computer audio** or one **App**. Chosen in the "Listen to" picker.
_Avoid_: Output device, loopback target, audio source

**All computer audio**:
The **Them source** that records whatever plays on the Windows default speakers. The default choice.
_Avoid_: System audio, everything

**App**:
A program that plays sound, such as Microsoft Teams, offered as a **Them source** by its friendly name. Its helper programs count as part of it.
_Avoid_: Process, exe

**Call app**:
An **App** that Murmur notices using the microphone, and offers to record as a **Meeting**.
_Avoid_: Detected app
