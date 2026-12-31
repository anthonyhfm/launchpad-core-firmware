<div align="center">
  <a href="https://fw.anthonyhfm.dev">
    <img src="header.svg" alt="CoreFW Header" width="100%">
  </a>
</div>

CoreFW is a full reimplementation of the firmware for the Novation Launchpad device series. Originally, it was a reverse engineering and binary injection project (`launchpad-injection-cfw`). It now supports all RGB and non-RGB Launchpads with accessible bootloaders.

> [!NOTE]
> This project does not redistribute official Novation firmware. CoreFW is custom firmware built through reverse engineering and independent reimplementation of the original firmware. This project is not affiliated with Novation.

## Installation

> [!WARNING]
> **Back up your data before flashing.** On first boot, CoreFW replaces user settings and Custom Modes on X and Mini MK3, and projects and templates on Pro MK3. There is no confirmation screen. On the original Pro, reinstalling Novation firmware 182 overwrites part of coreFS. Check the [release notes](../../releases) for your model before installing.

Follow the [installation guide](https://fw.anthonyhfm.dev) or download a [release](../../releases) and flash it through the bootloader's MIDI port.

### Pro MK3 storage and rollback

CoreFW keeps the Onboarding Drive and its visibility setting intact. The drive is available in Novation firmware when enabled. CoreFW presents the remaining space as one coreFS volume shared by apps, settings and user files. If CoreFW cannot verify the drive on first installation, it skips formatting and keeps settings in RAM until power-off.

**To return to Novation firmware, back up your coreFS files first.** Install build **483** or **465** and leave the device powered for several minutes before saving a project. USB and MIDI can become available while the firmware is still clearing coreFS. Verify your first save. Both builds were tested in CoreEMU with simulated flash.

## Features

- Performance optimizations for lightshow use
  - ARM Assembly intrinsics to process inputs and lights in parallel
  - Asynchronous MIDI processing
- coreFS storage for settings and palettes on X, Mini MK3, Pro MK3, the original Pro and MK2 (experimental on Pro and MK2)
- Native Rust apps on coreFS models. Installed apps appear after the built-in modes in Setup. Select a mode and exit Setup to start it. Only run trusted code. USB-MIDI hosts can change apps and app data while no custom app is active.
  - Apps that declare `sysex` can receive messages addressed to their exact manifest ID on the USB MIDI port. CoreFW acknowledges acceptance only after the running app returns `true` from `on_sysex`. See [Glow and the Python client](https://github.com/anthonyhfm/corefw-app-example#send-sysex-to-a-running-app) for the wire format and examples.
- [Roadrunner](https://github.com/anthonyhfm/lppmk3-roadrunner) support on the Launchpad Pro Mk3 (high-speed LED system)
- DAW integration: Session control on all targets, model-specific page navigation and native faders
- Multiple built-in color palettes
  - Novation palette
  - Mat1jaczyyy palette
  - MXOS palette
  - Launchpad S (legacy) palette
- 3 custom palette banks (RAM only on S and Mini MK1)
- Color palette editor
- FastLED Apollo Support
- Performance Mode
  - Bottom row mirroring on the Launchpad Pro Mk3
- Programmer Mode
- [Chord Mode](#chord-mode) with 14 chord slots, sustain and bank lock
- [Components](#components) with eight persistent Custom Modes on X, Mini MK3 and Pro MK3
- Custom boot animation

## Device Support

Novation Launchpad support:

| Device                          | Working | RGB | Custom Palettes | Highspeed LED |
| ------------------------------- | :-----: | :-: | :-------------: | :-----------: |
| Launchpad Pro Mk3               |   ✅    | ✅  |       ✅        |      ✅       |
| Launchpad X / FLPad             |   ✅    | ✅  |       ✅        |      ✅       |
| Launchpad Mini Mk3 / FLPad Mini |   ✅    | ✅  |       ✅        |      ✅       |
| Launchpad Pro                   |   ✅    | ✅  |       ✅        |      ✅       |
| Launchpad Mk2                   |   ✅    | ✅  |       ✅        |      ✅       |
| Launchpad Mini Mk1              |   ✅    | ❌  |       ❌        |      ❌       |
| Launchpad S                     |   ✅    | ❌  |       ❌        |      ❌       |

## Components

Custom Modes are part of **Live**. If you are in another mode, select **Live (12)** in Setup and exit Setup. You can use the Custom page without a DAW connection.

| Model | Open in Live | Select slots 1–8 |
| --- | --- | --- |
| Launchpad X | **Custom (97)** | Right edge, top to bottom (89, 79, 69, 59, 49, 39, 29, 19) |
| Launchpad Mini MK3 | **User (98)** | Right edge, top to bottom (89, 79, 69, 59, 49, 39, 29, 19) |
| Launchpad Pro MK3 | **Custom (96)** | Buttons **101–108**, left to right |

The selected slot lights up pale green. All eight slots start empty. Returning to Custom recalls your last selection. After a reboot, slot 1 is selected.

1. Open [Novation Components](https://components.novationmusic.com/) and select your model. Use the regular USB MIDI port. Its jack name is `LPX MIDI`, `LPMiniMK3 MIDI` or `LPProMK3 MIDI`.
2. Send a Custom Mode to a numbered slot or read a slot back. Uploads work in any app. Replacing the visible slot updates the grid immediately.
3. For an exported `.syx` file with destination `0x7F`, select the target slot on the Launchpad and send the file with a SysEx utility. This also reaches slots 4–8 on Mini MK3, whose Components interface offers three destinations. Use a file exported for the connected model.

The MIDI runtime supports notes, CCs, program changes, momentary pads, toggles, triggers, horizontal and vertical faders, and MIDI LED feedback. In Lighting Custom Modes, send the assigned note or CC number on MIDI channels 1, 2 and 3 for static, flashing and pulsing colours respectively. X and Mini MK3 also use the arrow buttons for octave and semitone changes when enabled in the template. The firmware accepts the current X and Mini MK3 universal format and Pro MK3 binary format version 1. Invalid templates leave the saved slot intact. If a write fails before the new catalog is published, the previous version remains on flash. If the flash chip fails to confirm publication, CoreFW stops accessing storage. Restart the device and read the slot back to check which complete version was saved.

During an upload the grid continues to use the current mapping until the write succeeds. Selecting a slot during the write silences the old mapping immediately. The selected slot becomes playable when the write finishes. The fader ignores echoes of its current value and values sent during the last 15–16 ms. Other values take over immediately. A host that sends an intentional correction matching a recent step should resend it after that interval. Incoming CC feedback also updates the next action of a toggle pad.

The runtime reads the master channel from X and Mini MK3 templates. On Pro MK3, pads and faders set to the global channel use MIDI channel 1. Select an explicit channel in the editor to use a different channel. The master channel cannot be changed on the device. Components receives pad aftertouch on Launchpad X only. Channel Aftertouch follows the strongest pressed pad on each MIDI channel. Lifting a toggle pad releases its pressure while the note stays on. The current Pro MK3 driver reports pad presses and releases without continuous pressure updates.

### Keyboard shortcuts

On **X and Mini MK3**, choose the **Keystroke** widget in [Novation Components](https://support.novationmusic.com/hc/en-gb/articles/360009860380-Launchpad-Components-Custom-Mode-Editor-Guide) and assign a key or shortcut. MIDI pads, faders and keyboard pads can share a slot. The Launchpad enumerates as both a MIDI device and a USB keyboard. The Pro MK3 retains its MIDI-only interface.

Keyboard pads send to the focused application while held. Up to six keyboard pads can be held together. They share Ctrl, Shift, Alt/Option and GUI (Command on macOS, Windows key on Windows). The host keyboard layout determines which characters appear. Switching slots, replacing the active template or leaving Components releases held keys. Loading a template and sending MIDI feedback never trigger key presses.

Run `sh tests/storage.sh` for the template, playback, USB and simulated flash regression tests. Run `sh tests/components-coreemu.sh` with the sibling CoreEMU checkout to exercise all three models. Pass individual Custom Mode `.syx` files as extra arguments to test real exports. The test uses emulated USB, pads and flash.

## Chord Mode

On **Launchpad Pro MK3**, select Live (12) in Setup, exit Setup and press **Chord (95)**. Hold **Shift** to light buttons **94–97** orange. Tap **Note (94)** or **Chord (95)** while holding Shift, then release Shift. Note and Chord pulse green while the shared settings are open. Choose a scale, root and MIDI channel, then tap Note or Chord to play.

The Pro MK3 switches pages as soon as you press a page button (93–98). Tap to stay on the new page. Hold for about 350 ms or use another control while holding the button to return to the previous page on release. This also works with Shift + Note or Shift + Chord. For example, hold Shift and Chord, tap a new root, then release Chord to resume playing with that root.

Setup fills three pads per row from left to right, starting at the bottom left. On **Launchpad X**, select **21** for Chord, the first pad in the second row. On the **original Pro, Mini MK3, MK2, Mini MK1 and S**, Note and Scale occupy 21 and 22, so select **23** for Chord. Exit Setup to play. Hold 96 to edit the scale and root, or use Shift + Note on the original Pro.

Grid addresses start at 11 in the lower left and increase by 1 to the right and 10 upwards. Columns 1–5 play individual notes and column 6 plays triads over the regular USB MIDI port. Up and Down change the octave.

- Hold one of the 14 bank pads in columns 7–8 above the bottom row and tap notes or triads to add or remove pitches. The last slot you press is the one you edit. Its pad and selected notes light up red. You can also hold the notes first to capture them in ascending pitch order. Each slot stores up to eight distinct pitches until power-off.
- Hold **17** for sustain. Tap **18** to lock the bank while playing melodies.
- Hold **Clear** (60 on Pro MK3, 89 elsewhere) and press a slot to erase it.

Run `sh tests/note.sh` for the Note, Scale and Chord tests across all seven device profiles. Use `sh tests/chord-coreemu.sh /path/to/launchpadpromk3-firmware-483.syx` to test all seven devices and compare the Pro MK3 grid with Novation firmware 483. Set `COREEMU_DIR` if the emulator checkout is outside the sibling `launchpad-core-emulator` directory.

## Roadmap

- Complete native Live instrument modes
- Note Mode
- Extend Components support to older Launchpads
- Sequencer Mode (X, Mini MK3, Pro and Pro MK3)
- Core Configurator app

... and more to come!

## Build

Builds use Rust 1.100.1 with the targets in `rust-toolchain.toml`. Release and development builds use `opt-level = 3` on all seven models, including the shared Note, Scale and Chord grid.

Build a firmware package using one of the cargo aliases:

```sh
cargo <device>
```

Available `<device>` targets:

| Alias     | Device                 |
| --------- | ---------------------- |
| `lppmk3`  | Launchpad Pro Mk3      |
| `lpx`     | Launchpad X            |
| `mini`    | Launchpad Mini Mk3     |
| `lpp`     | Launchpad Pro          |
| `mk2`     | Launchpad Mk2          |
| `minimk1` | Launchpad Mini Mk1     |
| `lps`     | Launchpad S            |

On 128 KiB MK2 units the firmware fits in the 50 KiB application slot. The upper 64 KiB is reserved for coreFS (60 KiB free on an empty volume). Custom apps remain supported. The MK2 build omits the sequencer. `cargo mk2` and `cargo all` produce `build/core-launchpad-mk2.syx`.

Back up files before changing firmware. Existing 16 KiB coreFS volumes expand in place. Returning to the old two-file release can overwrite files in the expanded area. Unrecognized storage can leave settings in RAM only.

To build all standard targets at once:

```sh
cargo all
```

### Flashing the firmware manually

For **Launchpad MK2**, hold Session, User 1, User 2 and Mixer while connecting USB. Send `core-launchpad-mk2.syx` once.

For Launchpad X, enter bootloader mode as follows.

- Unplug the Launchpad from USB, if it is connected.
- Hold the "Capture MIDI" button on the top right corner of the Launchpad.
- While holding the button, plug the Launchpad back into USB.

You are now in bootloader mode.

You can flash the firmware using our `flash.py` tooling. Here is an example for the Launchpad Pro Mk2

```shell
python3 tools/flash.py build/core-launchpad-pro.syx
```

You should see a device named something like "Launchpad MIDI Bootloader" appear in your MIDI devices list. Select it and the script will flash the firmware to your Launchpad.

After the flashing is complete, the Launchpad will automatically reboot into normal operating mode with your new firmware.

## Credits

[Kaskobi](https://www.youtube.com/@Kaskobi) - Boot Animations

[mat1jaczyyy](https://github.com/mat1jaczyyy) - The original lpp-performance-cfw for the Launchpad Pro Mk2

[zeph](https://github.com/ZephyrCodesStuff) - Low-level performance optimizations, improving code soundness and maintainability, refactoring

[Aezuro](https://github.com/Aezurolp) - Added rotation and setup button hold feature.

## License

CoreFW is licensed under the [GNU General Public License v3.0](LICENSE) (GPL-3.0-only).

Copyright (C) 2025-2026 Anthony Hofmeister and contributors.

This means that if you modify CoreFW and distribute or publish your modified
version (e.g. as a fork, a public build, or a firmware release), you must:

- release the full corresponding source code of your modified version under
  the GPL-3.0-only license as well,
- retain the original copyright notices and give credit to Anthony
  Hofmeister as the original author,
- clearly mark what you changed.
