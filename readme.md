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
> **Back up Novation user data before flashing.** First boot on X, Mini MK3 and Pro MK3 replaces that data automatically. Pro MK3 also loses the Onboarding Drive. On the original Pro, reinstalling Novation firmware 182 overwrites part of coreFS. Read the storage and rollback warnings in the [release notes](../../releases) before installing.

Visit [fw.anthonyhfm.dev](https://fw.anthonyhfm.dev) for a step-by-step installation guide that walks you through flashing CoreFW onto your Launchpad.

Alternatively, download the `.syx` file from the [releases page](../../releases) and flash it manually via the bootloader's MIDI port.

## Features

- Performance optimizations for lightshow use
  - ARM Assembly intrinsics to process inputs and lights in parallel
  - Asynchronous MIDI processing
- coreFS storage for settings and palettes on X, Mini MK3, Pro MK3 and the original Pro (experimental)
- [Roadrunner](https://github.com/anthonyhfm/lppmk3-roadrunner) support on the Launchpad Pro Mk3 (high-speed LED system)
- DAW integration: Session control on all targets, model-specific page navigation and native faders
- Multiple built-in color palettes
  - Novation palette
  - Mat1jaczyyy palette
  - MXOS palette
  - Launchpad S (legacy) palette
- 3 custom palette banks (RAM only on MK2, S and Mini MK1)
- Color palette editor
- FastLED Apollo Support
- Performance Mode
  - Bottom row mirroring on the Launchpad Pro Mk3
- Programmer Mode
- [Chord Mode](#chord-mode) with 14 chord slots, sustain and bank lock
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

## Chord Mode

On **Launchpad Pro MK3**, select Live (12) in Setup, exit Setup and press **Chord (95)**. Hold **Shift** to light buttons **94–97** orange. Tap **Note (94)** or **Chord (95)** while holding Shift, then release Shift. Note and Chord pulse green while the shared settings are open. Choose a scale, root and MIDI channel, then tap Note or Chord to play.

The Pro MK3 switches pages as soon as you press a page button (93–98). Tap to stay on the new page. Hold for about 350 ms or use another control while holding the button to return to the previous page on release. This also works with Shift + Note or Shift + Chord. For example, hold Shift and Chord, tap a new root, then release Chord to resume playing with that root.

On **all other models**, select **23** in Setup and exit. This is the third pad from the left in the second row from the bottom. Hold 96 to edit the scale and root, or use Shift + Note on the original Pro.

Grid addresses start at 11 in the lower left and increase by 1 to the right and 10 upwards. Columns 1–5 play individual notes and column 6 plays triads over the regular USB MIDI port. Up and Down change the octave.

- Hold one of the 14 bank pads in columns 7–8 above the bottom row and tap notes or triads to add or remove pitches. The last slot you press is the one you edit. Its pad and selected notes light up red. You can also hold the notes first to capture them in ascending pitch order. Each slot stores up to eight distinct pitches until power-off.
- Hold **17** for sustain. Tap **18** to lock the bank while playing melodies.
- Hold **Clear** (60 on Pro MK3, 89 elsewhere) and press a slot to erase it.

Run `sh tests/note.sh` for the Note, Scale and Chord tests across all seven device profiles. Use `sh tests/chord-coreemu.sh /path/to/launchpadpromk3-firmware-483.syx` to test all seven devices and compare the Pro MK3 grid with Novation firmware 483. Set `COREEMU_DIR` if the emulator checkout is outside the sibling `launchpad-core-emulator` directory.

## Roadmap

- Complete native Live instrument modes
- Note Mode
- Custom Modes via Novation Components on all Launchpads
- Sequencer Mode
- Core Configurator app

... and more to come!

## Build

Release builds use Rust 1.100.1 with the targets in `rust-toolchain.toml`. The shared Note, Scale and Chord grid uses `opt-level = "z"` to keep pad loops compact. The rest of the firmware, including the drivers and coreFS, uses `opt-level = 3`.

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

To build all targets at once:

```sh
cargo all
```

### Flashing the firmware manually

First of all, you need to put your Launchpad into bootloader mode.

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
