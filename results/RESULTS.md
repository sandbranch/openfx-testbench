# OpenFX plug-in results

These results say how each plug-in behaves in two small test hosts. They do not say whether it works in any editor.

Made by openfx-testbench 0.1.0 on 2026-12-28, Ubuntu 26.04.1 LTS x86_64, without a graphics card. Hosts: ofxtesthost c82d99cd (2026-12-16) and ofxprobe 0.10.1 (865d611c). This file is generated; the README explains the words.

## Overview

| Package | Version | Result |
|---|---|---|
| [Advanced Dirt Removal](https://github.com/fabiocolor/Advanced-Dirt-Removal) | 2.3.2 | skipped: the Linux download includes model weights licensed for non-commercial use only (CC BY-NC 4.0), and this version covers permissive plug-ins |
| [AnalogSEG](https://github.com/nicozarza-cloud/AnalogSEG) | 0.1.0 | passes in our test hosts |
| [Asciify](https://github.com/stoatworks-labs/asciify) | 1.0.8 | passes in our test hosts |
| [boilify](https://github.com/Microck/boilify) | 1.1.6 | passes in our test hosts |
| [Colourunder](https://github.com/stoatworks-labs/colourunder) | 0.2.1 | passes in our test hosts |
| [Datamosh](https://github.com/Woysful/ofx-datamosh) | 1.6.0 | passes in our test hosts |
| [Fabiocolor Deflicker](https://github.com/fabiocolor/fabiocolor-deflicker) | 1.1.0 | not covered |
| [Faded Balancer Pro](https://github.com/fabiocolor/Faded-Balancer-OFX) | 1.9.1 | passes in our test hosts; animation not checked |
| [FilmGate Stabilizer](https://github.com/fabiocolor/FilmGate-Stabilizer) | 1.5.0 | passes in our test hosts; never seen to change a picture; animation not checked |
| [Flomfy Denoise](https://github.com/lukaszomasta/Flomfy_Denoise_OFX) | 1.1.0 | has a problem |
| [Glasspectrum](https://github.com/wbarreto00/Glasspectrum) | 1.0.7 | passes in our test hosts |
| [LibreNoise](https://github.com/erinwnash/LibreNoise) | 0.2.1 (Linux build is experimental) | has a problem |
| [ntsc-rs](https://github.com/ntsc-rs/ntsc-rs) | 0.9.7 | passes in our test hosts |
| [Old Cathode](https://github.com/stoatworks-labs/old-cathode) | 1.0.10 | passes in our test hosts |
| [Official OpenFX examples](https://github.com/AcademySoftwareFoundation/openfx) | 1.5.1 | 5 of 5 passes in our test hosts |
| [purzOS](https://github.com/purzbeats/purzos-ofx) | 0.2.0 | 64 of 64 passes in our test hosts |

## Checks

Packages with several plug-ins show how many got each result.

| Package | Loads | Float | 8-bit | Repeats | Parameter | Animation | Sequence | Clean picture | Unloads |
|---|---|---|---|---|---|---|---|---|---|
| AnalogSEG | pass | pass | unsupported | pass | pass | pass | pass | pass | pass |
| Asciify | pass | pass | pass | pass | pass | pass | pass | pass | pass |
| boilify | pass | pass | pass | pass | pass | pass | pass | pass | pass |
| Colourunder | pass | pass | pass | pass | pass | pass | pass | pass | pass |
| Datamosh | pass | pass | pass | pass | pass | pass | pass | pass | pass |
| Fabiocolor Deflicker | pass | unsupported | unsupported | not run | not run | not run | not run | not run | pass |
| Faded Balancer Pro | pass | pass | unsupported | pass | pass | not run | pass | pass | pass |
| FilmGate Stabilizer | pass | pass | unsupported | pass | unresolved | not run | pass | pass | pass |
| Flomfy Denoise | pass | pass | pass | pass | pass | pass | pass | FAIL | pass |
| Glasspectrum | pass | pass | unsupported | pass | pass | pass | pass | pass | pass |
| LibreNoise | pass | pass | pass | pass | pass | pass | pass | ERROR | pass |
| ntsc-rs | pass | pass | pass | pass | pass | pass | pass | pass | pass |
| Old Cathode | pass | pass | pass | pass | pass | pass | pass | pass | pass |
| Official OpenFX examples | 5 pass | 4 pass, 1 unsupported | 5 pass | 5 pass | 3 pass, 2 n/a | 3 pass, 2 n/a | 5 pass | 4 pass, 1 n/a | 5 pass |
| purzOS | 64 pass | 64 pass | 64 pass | 64 pass | 64 pass | 64 pass | 64 pass | 64 pass | 64 pass |

## Problems, open questions and remarks

- **Datamosh** (`com.github.ofxdatamosh.Datamosh`), warnings: note. property Source: neither defined in this set nor known to the specification; refused / com.github.ofxdatamosh.Datamosh: OfxImageEffectActionGetFramesNeeded answered kOfxStatOK but set nothing in its out-args; taking it as kOfxStatReplyDefault / plugin fetched clip Source at time 2 but said it needs only 3..3
  - Whose fault: the plug-in's. When a host asks which frames it needs, version 1.6.0 answers under a property name the specification does not define (it should be OfxImageClipPropFrameRange_Source), so hosts read it as 'only the current frame'. An editor that prepares only the announced frames may then show no effect.
- **FilmGate Stabilizer** (`com.fabiocolor.filmgatestabilizer`), parameter: unresolved. none of 54 settings tried changed the picture
  - Whose fault: nobody's, this is expected. It steadies scanned film by its frame edges or perforations. The test picture has none, and the plug-in says so ('no frame edge found') and leaves the picture alone. The bench therefore does not show whether the stabilizing itself works.
- **Flomfy Denoise** (`com.flomfy.FlomfyDenoise`), clean picture: FAIL. 172800 of 172800 color values are not numbers (NaN or infinity)
  - Whose fault: the plug-in's. On a smooth gradient without any noise, at the default settings, every pixel becomes NaN, which is no color at all. Both test hosts show it. With a tiny amount of noise added (0.2 percent) the same picture is fine, so camera footage is unlikely to trigger it. Setting Amount to 0 also avoids it.
- **Flomfy Denoise**, remark: It sometimes hangs or crashes, so one clean run proves little. On a busy 24-thread machine, 300 separate runs of five small frames in ofxtesthost, four at a time, gave 294 good ones, 4 that were stuck until the 20 second limit and 2 that crashed. The likely cause is a race in the plug-in's own thread pool (class Pool in src/fd_core.cpp, version 1.1.0): that class, compiled on its own and given many small jobs, also got stuck.
- **Glasspectrum** (`com.glasspectrum.lensemulator`), warnings: note. property OfxPluginPropGrouping: neither defined in this set nor known to the specification; refused
  - Whose fault: the plug-in's. It sets its menu group under a property name that does not exist (OfxPluginPropGrouping instead of OfxImageEffectPluginPropGrouping), so hosts show it without a group. Rendering is not affected.
- **LibreNoise** (`org.librenoise.denoiser_v02`), clean picture: ERROR. render failed: kOfxStatFailed
  - Whose fault: the plug-in's. It measures the noise first, and gives up with a bare error when a picture has none. Both test hosts show it, and with a tiny amount of noise added (0.2 percent) the same picture renders. In an editor this could mean an error on titles and graphics.
- **LibreNoise**, remark: It can become extremely slow on a busy computer. With three renders at once on a busy 24-thread machine, all 30 runs went over 20 seconds; with OMP_WAIT_POLICY=passive none took over 1.2. Its GNU OpenMP threads use the processor while they wait. The bench sets that variable for every plug-in; an editor that does not may see such pauses.

## Downloads

| Package | License | File | SHA-256 |
|---|---|---|---|
| AnalogSEG | [MIT](https://github.com/nicozarza-cloud/AnalogSEG/blob/v0.1.0/LICENSE) | [AnalogSEG-0.1.0-linux-x86_64.tar.gz](https://github.com/nicozarza-cloud/AnalogSEG/releases/download/v0.1.0/AnalogSEG-0.1.0-linux-x86_64.tar.gz) | `dd7b4f4d678e5b5b52d9b0457a0a339d0de3508875e2ac7241f4fc3fcf3b4b72` |
| Asciify | [MIT](https://github.com/stoatworks-labs/asciify/blob/v1.0.8/LICENSE) | [asciify-ofx-linux-x86_64.zip](https://github.com/stoatworks-labs/asciify/releases/download/v1.0.8/asciify-ofx-linux-x86_64.zip) | `1cf92ae82b1b4eb1c8916ed23c466a52884e68f159a36b249ae76f0d4dd216b4` |
| boilify | [MIT](https://github.com/Microck/boilify/blob/v1.1.6/LICENSE) | [boilify-v1.1.6-linux.zip](https://github.com/Microck/boilify/releases/download/v1.1.6/boilify-v1.1.6-linux.zip) | `69a1a9ea3916c7eeb0742adcd63c19b59504f03ef3381ea0f03fe90a4f2fa9d0` |
| Colourunder | [MIT](https://github.com/stoatworks-labs/colourunder/blob/v0.2.1/LICENSE) | [colourunder-ofx-linux-x86_64.zip](https://github.com/stoatworks-labs/colourunder/releases/download/v0.2.1/colourunder-ofx-linux-x86_64.zip) | `a0c0b116c13958a389a1eca9594b15e8e4be3e8df47daad3cde2592df39c89ad` |
| Datamosh | [MIT](https://github.com/Woysful/ofx-datamosh/blob/v1.6.0/LICENSE) | [ofx-datamosh-v1.6.0-linux-x86_64.zip](https://github.com/Woysful/ofx-datamosh/releases/download/v1.6.0/ofx-datamosh-v1.6.0-linux-x86_64.zip) | `abc6be4becdb1a712601cc264b37a82488070c0b0affbd54593509ab1be57888` |
| Fabiocolor Deflicker | [MIT](https://github.com/fabiocolor/fabiocolor-deflicker/blob/v1.1.0/LICENSE) | [FabiocolorDeflicker-1.1.0-linux-x64.zip](https://github.com/fabiocolor/fabiocolor-deflicker/releases/download/v1.1.0/FabiocolorDeflicker-1.1.0-linux-x64.zip) | `600d5c619681e8fbb315de6fcf3bf78cc3a6d65a5754bb44ec33b866cf25533c` |
| Faded Balancer Pro | [MIT](https://github.com/fabiocolor/Faded-Balancer-OFX/blob/v1.9.1/LICENSE) | [FadedBalancerPro-ofx-bundle-linux-x86_64.tar.gz](https://github.com/fabiocolor/Faded-Balancer-OFX/releases/download/v1.9.1/FadedBalancerPro-ofx-bundle-linux-x86_64.tar.gz) | `f0ec3dc9f8a633ff73ba6faf195c069586c201bf0704cf49e9f1ae40f87703e3` |
| FilmGate Stabilizer | [MIT](https://github.com/fabiocolor/FilmGate-Stabilizer/blob/v1.5.0/LICENSE) | [FilmGateStabilizer-1.5.0-linux-x86_64.tar.gz](https://github.com/fabiocolor/FilmGate-Stabilizer/releases/download/v1.5.0/FilmGateStabilizer-1.5.0-linux-x86_64.tar.gz) | `595791a6edbee1b0825e0b3b359e8b2b2716ab98400b049aa5660c346b244814` |
| Flomfy Denoise | [MIT](https://github.com/lukaszomasta/Flomfy_Denoise_OFX/blob/v1.1.0/LICENSE) | [FlomfyDenoise-v1.1.0-OpenFX.zip](https://github.com/lukaszomasta/Flomfy_Denoise_OFX/releases/download/v1.1.0/FlomfyDenoise-v1.1.0-OpenFX.zip) | `500fa58b8e3d433fb8290d89e3b24a56013d1980a8d3c85104f83a9507333a06` |
| Glasspectrum | [MIT](https://github.com/wbarreto00/Glasspectrum/blob/v1.0.7/LICENSE) | [Glasspectrum-v1.0.7-Linux.zip](https://github.com/wbarreto00/Glasspectrum/releases/download/v1.0.7/Glasspectrum-v1.0.7-Linux.zip) | `c28565ee16462bdcd91a136309614a85ec7278c03d5a9abbe5c23dd6d16e9067` |
| LibreNoise | [Apache-2.0](https://github.com/erinwnash/LibreNoise/blob/v0.2.1/LICENSE) | [LibreNoise-v0.2.1-linux-x86_64-experimental.zip](https://github.com/erinwnash/LibreNoise/releases/download/v0.2.1/LibreNoise-v0.2.1-linux-x86_64-experimental.zip) | `73460202ac211a4920f1f497c4fd1f3dabdedfd770d84946c0d6c85e4b126815` |
| ntsc-rs | [MIT OR Apache-2.0 OR ISC](https://github.com/ntsc-rs/ntsc-rs/blob/v0.9.7/LICENSE-MIT) | [ntsc-rs-linux-openfx.zip](https://github.com/ntsc-rs/ntsc-rs/releases/download/v0.9.7/ntsc-rs-linux-openfx.zip) | `3d8369b638ea7b13714d3587cfe953442972203a9ee43ff8f7b5aa586ce19172` |
| Old Cathode | [MIT](https://github.com/stoatworks-labs/old-cathode/blob/v1.0.10/LICENSE) | [old-cathode-ofx-linux-x86_64.zip](https://github.com/stoatworks-labs/old-cathode/releases/download/v1.0.10/old-cathode-ofx-linux-x86_64.zip) | `f9a68e08d7cf070c9f6ef31326cc32bee87aadf6f73b6c48cb85696085355642` |
| Official OpenFX examples | [BSD-3-Clause](https://github.com/AcademySoftwareFoundation/openfx/blob/OFX_Release_1.5.1/LICENSE.md) | [openfx_plugins-linux-ubuntu-1.5.1.tar.gz](https://github.com/AcademySoftwareFoundation/openfx/releases/download/OFX_Release_1.5.1/openfx_plugins-linux-ubuntu-1.5.1.tar.gz) | `204cbfd429ff2efae9dd231be190197ee7adac32ab101db08e3105b0fb5e8994` |
| purzOS | [MIT](https://github.com/purzbeats/purzos-ofx/blob/v0.2.0/LICENSE) | [purzos-ofx-linux-x64.zip](https://github.com/purzbeats/purzos-ofx/releases/download/v0.2.0/purzos-ofx-linux-x64.zip) | `1c3afb450024606ed4c2e6f39ef46cc432659ef98e2ece2b59a4b59d219b641e` |

## The bench's check of itself

Our own plug-ins, each broken in one way. The bench must notice every one.

| Plug-in | Check | Expected | Got | Noticed |
|---|---|---|---|---|
| GOOD | parameter | pass | pass | yes |
| CRASH_LOAD | load | CRASH | CRASH | yes |
| CRASH_RENDER | render_float | CRASH | CRASH | yes |
| HANG | render_float | HANG | HANG | yes |
| RETURN_ERROR | render_float | ERROR | ERROR | yes |
| OVERRUN | render_float | FAIL | FAIL | yes |
| EMPTY | render_float | FAIL | FAIL | yes |
| NOT_A_NUMBER | render_float | FAIL | FAIL | yes |
| SMALL_AREA | render_float | note | note | yes |
| EARLY_EXIT | render_float | ERROR | ERROR | yes |
| CRASH_UNLOAD | unload | CRASH | CRASH | yes |
| UNSTABLE | repeat | note | note | yes |
| DEAF | parameter | unresolved | unresolved | yes |
