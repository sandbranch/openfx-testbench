# OpenFX plug-in test bench

OpenFX (OFX) plug-ins are video effects that work in many editors. This bench
checks freely licensed ones on Linux, the same way every time, and writes down
what happened. The latest results are in [results/RESULTS.md](results/RESULTS.md),
and for programs in [results/results.json](results/results.json).

It is not an editor and not part of one. **"Passes in our test hosts" does not
mean "works in your editor".** It means the plug-in loads, renders and quits
properly in two small test programs, so an editor has a fair chance.

## Run it

You need a 64-bit Linux computer with glibc 2.38 or newer (`ldd --version` shows
yours) and bubblewrap 0.7 or newer. Ubuntu 24.04 and Debian 13 have both. On those,
install the programs in the first line, and the libraries that some plug-ins expect
in the second:

```sh
sudo apt install bubblewrap curl git unzip g++ libexpat1-dev
sudo apt install ocl-icd-libopencl1 libgl1 libgomp1 libwayland-client0
```

Without one of those libraries, or with an older glibc, the plug-in that needs it is
listed as "not tested", with the name of what is missing.

You also need [Rust](https://rustup.rs) 1.88 or newer. Then, in this folder:

```sh
cargo run --release -- run            # everything, about a minute
cargo run --release -- run ntsc-rs    # only one, written to work/partial/
cargo run --release -- list           # the names you can use
cargo run --release -- self-check     # only test the bench itself
```

The first run also downloads the plug-ins (about 25 MB) and builds one tool.
Everything lands in `work/`, which you can delete at any time. No graphics card
is needed.

The command succeeds when the bench itself is in order, even if plug-ins have
problems. It fails if a download is missing or changed, if one of our own broken
plug-ins goes unnoticed, or if an official OpenFX example has a problem.

### If the sandbox does not start

The message then begins with "the sandbox did not start". Ubuntu 24.04 and newer let
only approved programs create this kind of sandbox
([Ubuntu's explanation](https://discourse.ubuntu.com/t/understanding-apparmor-user-namespace-restriction/58007)).
On Ubuntu 24.04 the approval for bubblewrap is a ready-made file that is not switched on.
This installs it and switches it on (we have not tried it on 24.04 ourselves):

```sh
sudo apt install apparmor-profiles
sudo cp /usr/share/apparmor/extra-profiles/bwrap-userns-restrict /etc/apparmor.d/
sudo apparmor_parser --replace /etc/apparmor.d/bwrap-userns-restrict
```

Ubuntu 26.04, where we run the bench, has it switched on already.

## Is that safe?

Plug-ins are programs written by strangers. Each one runs in a sandbox
([bubblewrap](https://github.com/containers/bubblewrap)) with no network and no
view of your home folder. On your disk it can only write to one folder inside
`work/`. There is no limit on the memory all its processes use together, so a hostile
one could still slow your computer down. The bench tests the sandbox first and stops
if it is not tight. Nothing is installed, and install scripts in the downloads are
never run.

## Read the results

| Word | Meaning |
|---|---|
| pass | The check was done and the result is right |
| note | Worth knowing, but allowed |
| n/a | The check makes no sense here, such as input footage for a title generator |
| not run | The check was not done; `results.json` says why |
| unsupported | The plug-in does not offer this, or it needs a graphics card |
| unresolved | Something looks odd, and the bench cannot tell whether it is a fault |
| FAIL | It finished, but the result is wrong |
| ERROR | The plug-in or the test host reported an error |
| HANG | No answer within the time limit |
| CRASH | The plug-in took the test host down |

A problem can also lie in the test host. The results say "Cause: not known" until a
person has looked into it. A crash or hang counts even if the picture was finished.

The checks, for each plug-in:

- **Loads**: it loads, describes itself and can be created.
- **Float** and **8-bit**: one frame in each kind of pixel. The picture must have
  the right size, hold real numbers in its colors, and not be completely empty. The
  plug-in must not write just outside its picture.
- **Repeats**: the same frame twice. A difference is only a note, since noise can
  be intended.
- **Parameter**: some setting changes the picture.
- **Animation**: a setting that moves over five frames changes the picture.
- **Sequence**: five frames in a row, of a still and of moving footage with a cut.
- **Clean, 1 frame** and **5 frames**: a smooth gradient without any noise, as a clip of
  only one frame and as a clip of five. Some plug-ins work differently when a clip has
  no other frames.
- **Unloads**: it is destroyed, unloaded, and the program ends normally.

`results.json` also says whether both hosts gave the same picture, and what
ofxtesthost warned about.

## Add a plug-in

Add a file to `recipes/`, for example `recipes/my-effect.toml`:

```toml
name = "My Effect"
page = "https://github.com/someone/my-effect"
license = "MIT"
license_url = "https://github.com/someone/my-effect/blob/v1.0/LICENSE"
version = "1.0"
url = "https://github.com/someone/my-effect/releases/download/v1.0/my-effect-linux.zip"
sha256 = "the output of: sha256sum my-effect-linux.zip"
expected_files = ["MyEffect.ofx.bundle/Contents/Linux-x86-64/MyEffect.ofx"]
```

Use the author's own download, a `.zip` or `.tar.gz`. Read the license first: only
permissive ones (MIT, BSD, Apache and similar) belong here for now. To leave a
plug-in out on purpose, replace the last three lines with `skip = "the reason"`.
When you know why a check failed, add it under `[[findings]]`; the existing recipes
show how. All fields are explained in [src/recipe.rs](src/recipe.rs).

## Limits

- No graphics card: CUDA, OpenCL, OpenGL and Metal rendering is not covered.
- Small pictures only (320x180), at full scale, without tiles, fields or overlays.
- Buttons, file choosers, presets and saving projects are not tried.
- A plug-in with several uses, such as filter and transition, is tested in one.
- Transparency is not judged. A picture that is wrongly see-through passes, and alpha
  values that are not numbers only give a warning.
- Reading outside a picture is not noticed, nor is writing far outside it, unless the
  plug-in crashes.
- A part of the picture that was left empty is not noticed.
- In ofxtesthost, a check of a single frame uses a clip of only that frame.
- Plug-ins run with `OMP_WAIT_POLICY=passive`, which your editor may not set. It keeps
  waiting threads of GNU OpenMP from using the processor.
- Whether an effect looks good, or does what its author says, is for people.

## What it is built from

We looked for a finished test host before writing one, and found two. Together
they do everything needed, so the bench has no host of its own. It runs them,
judges the pictures and writes the report.

| Used | License | For |
|---|---|---|
| [ofxtesthost](https://lf-aswf.atlassian.net/wiki/spaces/OFX/pages/1639481346), from the OpenFX project | BSD-3-Clause | Most checks |
| [ofxprobe](https://github.com/stoatworks-labs/resolume-ofx-bridge), by Stoatworks Labs | MIT | Moving footage, transitions and a second opinion |
| [OpenFX](https://github.com/AcademySoftwareFoundation/openfx) headers, examples and host library | BSD-3-Clause | Our broken plug-ins, the known-good examples, and building ofxprobe |

They are downloaded in the exact versions listed in [tools.toml](tools.toml) and are
not stored here. [openfx-runner](https://github.com/nweston/openfx-runner) (MIT) was
considered too; it knows only the filter use, and only one frame.

Written from the OpenFX specification and headers, and the documentation and
source of the projects above. To explain problems, we also read parts of the
public source of Datamosh and Flomfy Denoise (MIT) and LibreNoise (Apache-2.0). No
GPL, LGPL or AGPL source was read, and no code was copied from any of these.

## License

MIT or Apache-2.0, whichever you prefer: [LICENSE-MIT](LICENSE-MIT),
[LICENSE-APACHE](LICENSE-APACHE). The tested plug-ins have their own licenses, listed
in the results. The downloads of AnalogSEG, Fabiocolor Deflicker, Faded Balancer Pro,
Flomfy Denoise and the OpenFX examples also contain NVIDIA's CUDA runtime, which has
[NVIDIA's own terms](https://docs.nvidia.com/cuda/eula/). The bench does not pass any
of these files on.
