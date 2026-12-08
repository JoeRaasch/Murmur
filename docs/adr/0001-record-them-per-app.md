# Record Them per app with Windows process loopback

**Them** used to be recorded from the Windows default speakers only, through cpal's WASAPI loopback. Call apps such as Teams often play to another device (a headset, or the Communications device), so Murmur heard only the user. We now let the user pick an **App** and record it with Windows process loopback (`ActivateAudioInterfaceAsync` with `AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK`, including the app's process tree), which captures that app's sound whatever device it plays to. **All computer audio** stays the default and keeps the old cpal path.

## Considered Options

- **Pick an output device.** Simpler and stays inside cpal, but the user has to know which device the call app uses, and it breaks when they change headsets mid-call.
- **Record every active output device and mix them.** No choice needed, but it records music and notification sounds from other devices too, and doubles the work on slow PCs.

## Consequences

- Process loopback needs Windows 10 version 2004 or later; older Windows hides the picker.
- cpal can't do process loopback, so this path talks to WASAPI directly through the `windows` crate. Keep it in its own module so the rest of the meeting pipeline still just receives sample blocks and a sample rate.
- An app's sound can come from a helper process (new Teams uses several). Including the process tree covers helpers started by the app; the app list groups sessions by app so the user sees one "Microsoft Teams".
