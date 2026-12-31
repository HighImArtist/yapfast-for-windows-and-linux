# Packaging and releases

How the Linux and Windows releases are made and published. Building and
checking Yapfast for development is in [building](building.md).

## The plugin helper

Every release has the plugins feature, and plugins run in `yapfast-plugins`, a
binary of its own that Yapfast looks for beside its own executable (or where
`YAPFAST_PLUGINS` says). A package with only `yapfast` starts, and its Plugins
page says plugins can't run. Each package ships it: the AppImage copies it into
`usr/bin` beside the app (`nix/appimage.nix`), `nix/package.nix` installs and
wraps it, the PKGBUILD installs it into `/usr/bin`, and
`scripts/package-windows.py` puts `yapfast-plugins.exe` beside `yapfast.exe`,
refusing to make a package without it. A plain `cargo build` at the root builds
it, as the workspace's default members include `crates/yapfast-plugin-host`.

## Linux AppImage

`scripts/build-appimage` makes the Linux release in `target/dist/linux`, for
the architecture of the machine it runs on: Nix builds natively, and
`scripts/package-linux.py` names the file after `uname -m` and runs it to
check it. So the x86_64 AppImage needs an x86_64 Linux machine with Nix, and
the aarch64 one an aarch64 Linux machine with Nix. Each build produces
`Yapfast-VERSION-ARCH.AppImage`, its `.zsync` file, the source snapshot and
`SHA256SUMS.txt`. AppImageUpdate and managers such as Gear Lever use the
runtime's architecture-specific update information,
`gh-releases-zsync|yapfast|yapfast|latest|Yapfast-*-ARCH.AppImage.zsync`.
The first build compiles every dependency in the Nix sandbox; packing takes
about 10 seconds after that.

`nix/package.nix` builds the Discord-only release binary.
On aarch64, Nix's Cargo build hook uses GCC as the linker driver. The package
passes `-fuse-ld=lld` to link the ARM64 WebRTC archive with LLD.

`nix/appimage.nix` puts the binary in an AppDir with the desktop file, the icons and
the AppStream metainfo, `packaging/linux/io.github.yapfast.Yapfast.metainfo.xml`.
It sets the binary's interpreter to `/lib64/ld-linux-x86-64.so.2` on x86_64 or
`/lib/ld-linux-aarch64.so.1` on aarch64, and removes Nix's RUNPATH so the binary
runs on the host's loader, glibc and libstdc++, as
one built on a distribution would. That's what lets the host's GPU driver,
Mesa or NVIDIA's, load into it: a driver needs the glibc it was built for, and
NVIDIA's must match the kernel module, so neither can come in the AppImage.
Nothing else is bundled either. Besides the C and C++ runtimes, the binary
links only GLib and PulseAudio's client, which every desktop has, and it
loads EGL, Vulkan, Wayland, X11 and PipeWire at runtime.

The derivation fails if the binary links anything else, or asks for a glibc
newer than 2.39 or a libstdc++ newer than GCC 14's. That covers Ubuntu 24.04,
Fedora 40, Debian 13 and anything newer. The release build links the
compatibility versions (`GLIBC_2.2.5` on x86_64, `GLIBC_2.17` on aarch64) of
the libm functions whose defaults changed in glibc 2.43 and 2.44, including
`remainderf` on aarch64. If a build exceeds a version limit, the log lists the
symbols that require the newest version.
Raise the floors in `nix/appimage.nix` only knowing which distributions that
drops. Older ones, such as Ubuntu 22.04, would need a build against their own
glibc.

`scripts/package-linux.py`, which runs in the development shell, with
squashfs-tools and zsync added from the shell's nixpkgs, adds the
licenses and notices, `THIRD-PARTY.json`, `SOURCE.txt` and `BUILD.json` to
`usr/share/doc/yapfast`, as the Windows package has them, through the helpers
in `scripts/release_package.py` that both packaging scripts use. Then it
packs the AppDir with mksquashfs
(zstd level 19, 1 MiB blocks, fixed owners and times, so the same AppDir packs
to the same file) behind AppImage's official type-2 runtime, pinned by hash.
The runtime is static: it mounts the image with FUSE 3's `fusermount3` and
needs no libfuse, and `--appimage-extract-and-run` runs it without FUSE at all.
The flake sees only the files Git tracks, so add a new file under `nix/` or
`packaging/` before building.

Screen sharing hasn't been tried from the AppImage, and nobody has run the
aarch64 AppImage yet beyond the nightly's `--smoke-test`.

## Windows ZIPs and installer

On x86_64 Linux, the Windows Nix shells cross-build with MSVC's files: `#windows`
for x64 and `#windows-arm64` for ARM64, each with its own WebRTC archive.

```sh
nix develop path:./nix#windows --command scripts/build-windows
nix develop path:./nix#windows-arm64 --command scripts/build-windows
```

`target/dist/discord` then holds `Yapfast-VERSION-windows-x64.zip`, the
per-user installer `Yapfast-VERSION-windows-x64-setup.exe`, and
`Yapfast-VERSION-windows-arm64.zip`. There's no ARM64 installer: Inno Setup
runs under Wine only in the x64 shell, and the ARM64 ZIP is portable only. For
the Matrix preview, pass `full`, and the files land in `target/dist/full`. The
[Windows guide](windows-beta.md) has the rest.

`scripts/package-windows.py --installer-from-zip ZIP` makes the same installer
on Windows from the x64 ZIP, with Inno Setup's own installer, pinned by
SHA-256, unpacked into a temporary folder. The nightly uses it, since Wine
doesn't start on GitHub's Linux runners.

## Arch Linux packages

`packaging/arch/PKGBUILD` builds the Discord-only release from source with
Arch's toolchain, as `nix/package.nix` builds it: `cd packaging/arch && makepkg
-si`. It clones the tag of its `pkgver`, which `scripts/set-version` sets to a
stable version, so run `scripts/set-version 0.2.0` before committing and
tagging `v0.2.0`. The tag's commit holds the PKGBUILD, which can't hold its own
checksum, so that source has none; the libwebrtc archive keeps its own.
Nothing builds this PKGBUILD automatically: build it in a clean
`archlinux:base-devel` container before a release, about 6 minutes from cold.

The releases carry a package of their own binary instead. `scripts/package-arch`,
run after `scripts/build-appimage`, packs the AppImage's binary, desktop file,
icon, metainfo and notices into `yapfast-VERSION-1-x86_64.pkg.tar.zst` beside
it, through `packaging/arch/release.PKGBUILD`, and adds it to
`SHA256SUMS.txt`. It's the AppImage's binary, which runs on the host's loader
and libraries, so the two packages can't differ. The script runs makepkg in an
`archlinux:base-devel` container with Docker, then installs the package there
and runs `yapfast --smoke-test`, in about 20 seconds. A nightly's version
becomes `0.2.0nightly.20261020.5`, which pacman sorts after 0.1.0 and before
0.2.0, as SemVer sorts the nightly; with a dot before `nightly`, pacman would
sort it after 0.2.0. `sudo pacman -U` installs the file or its link; there's no
repository, so `pacman -Syu` doesn't update it.

## Stable releases

A stable release is built on the maintainer's own machines, not on GitHub.
Write what it brought in `assets/whats-new.md` first, and name the summary at
the top after it ([What's new](#whats-new)): the program shows that text, so it
has to be in before the build.
After `scripts/set-version VERSION` and the release's commit, from that commit:

- On x86_64 Linux with Nix: `scripts/build-appimage` and
  `scripts/package-arch`, then `scripts/build-windows` in both Windows shells
  ([above](#windows-zips-and-installer)). That makes the x86_64 AppImage and
  its `.zsync` file, the Arch package, both Windows ZIPs and the x64
  installer. No Windows machine is needed.
- On an aarch64 Linux machine with Nix: `scripts/build-appimage`, for the
  aarch64 AppImage and its `.zsync` file. This is the one file that needs ARM64
  hardware; the ARM64 Windows ZIP is cross-built with the rest.

A release can go out without the aarch64 AppImage. Then an aarch64 AppImage
can't update to it: About says there's no AppImage for this version, and
AppImageUpdate finds no `.zsync` file. The ARM64 builds have had no run on
ARM64 hardware beyond the nightly's `--smoke-test`; try them on a real
ARM64 PC before the first stable release that carries them.

Put every build's packages in one clean directory, without the builds' own
`SHA256SUMS.txt` files. Each build zips the same source snapshot, so `cmp` the
`Yapfast-VERSION-source.zip` files and keep one.
In that directory run `sha256sum -- * > SHA256SUMS.txt`, then sign it
([Signing releases](#signing-releases)).

## Nightly releases

Releases are built locally, but a nightly of `main` builds on GitHub: Actions,
Nightly, Run workflow. `.github/workflows/nightly.yml` names it after the next
minor version, the day (UTC) and the workflow's run number, such as
`v0.2.0-nightly.20261020.5`, and titles it as the stable releases are, with the
commit: `Yapfast 0.2.0-nightly.20261020.5 (396abe2)`. The run number puts two
nightlies of one day in order, as a commit hash wouldn't, and gives a second
run on one commit a tag of its own. `scripts/set-version` writes that version
into `Cargo.toml` and `Cargo.lock` before building, so the app reports it and
the packages and `SOURCE.txt` name it. Both Linux runners install GLib and the
PulseAudio client libraries on the host for the smoke test. They build the
x86_64 and aarch64 AppImages with `scripts/build-appimage` and start each
with `--smoke-test`. The x86_64 runner also runs `scripts/package-arch`. The
Linux build has no cache: it compiles in the Nix sandbox, which can't reach
one. Two more jobs run `scripts/build-windows` in the x64 and ARM64 Windows
shells, with cargo-xwin's MSVC files and the compiled Rust dependencies
(Kache) cached between runs, per architecture. A Windows runner makes the x64
installer from the x64 ZIP with `scripts/package-windows.py
--installer-from-zip`, installs it and starts the installed copy with
`--smoke-test`; an ARM64 Windows runner starts the ARM64 ZIP's
`yapfast.exe` the same way. The last job checks that every build zipped the
same source snapshot (each zips it with the commit's time on every file, so
they make the same file), and publishes the AppImages and their `.zsync`
files, the Arch package, both Windows ZIPs, the installer, the source snapshot,
`SHA256SUMS.txt` and its signature by the nightly key ([Signing
releases](#signing-releases)) as a prerelease on that commit. The release's
notes list the commits since the previous nightly, or the latest release, each
with its author's GitHub account: features and fixes by their Conventional
Commit type, the rest folded away (`.github/nightly-notes.jq`). Every nightly
stays on the releases page. A prerelease is never
`latest`, so the AppImage's update information leaves stable installs on stable
releases, and takes a nightly AppImage to the latest stable release, not the
next nightly.

## Which build is running

Settings shows which build it's in, in two lines under its sections, and
`yapfast --version` prints it, so a report says at once whether it comes from
a stable release, a nightly or a build from source, and whether that has a fix
or a feature. A click on the lines copies them as one line for a bug report:

```
Yapfast v0.4.0-nightly.20261107.12 · Nightly · 59391f96 · 2026-11-07
```

The channel is Stable, Nightly, Pre-release (a release whose version has some
other prerelease part, such as `0.5.0-rc.1`) or Development build, and the
commit and its day, in UTC, follow. A development build's first line names its
commit, not the version of the release it grew from. `src/build_info.rs` makes
the text, and `build.rs` gives it the commit.

A build is a release only when its packaging says so. `Cargo.toml` holds a
stable release's version between releases too, so the version alone would call
every build from source a stable release. `scripts/build-windows`, the
`release` package in the flake (which the AppImage holds) and the Arch
PKGBUILD set `YAPFAST_RELEASE`; a plain `cargo run` doesn't, and is a
development build. A nightly of upstream's says what it is in its version,
which only the Nightly workflow sets; one of this project's has a number after
the dash, `0.5.3-1`, and `YAPFAST_RELEASE` like a stable release.

The commit comes from Git where the build runs in a checkout of this
repository. Nix's sandbox has no Git, so the flake gives it `self.rev` as
`YAPFAST_COMMIT`, and the commit's time as `YAPFAST_COMMIT_DATE`; a release
built after `scripts/set-version` has a dirty tree, and the flake's
`dirtyRev` names its commit as well. This makes Nix rebuild the program for a
new commit even when no file it reads changed. A build outside a repository,
such as a source archive, names no commit. A build doesn't look for edits to
files on top of the commit, so a development build can't say it has them.

## Newer releases

Yapfast looks for a new version when it starts and every hour, with one
request for this project's list of releases
(`api.github.com/repos/HighImArtist/yapfast-for-windows-and-linux/releases`),
and one for the newest stable release if nightlies fill that list,
that carry only `Yapfast/VERSION` as its user agent and no account or
identifier. Check for updates under Settings, About turns it off. A build from
source is never offered an update. A copy a package manager keeps says to
update through it.

`src/update.rs` compares versions as SemVer does and decides from the list what
to offer, in functions the tests call without a network.

| Version | Tag | Who gets it | Key |
|---|---|---|---|
| `0.5.2` | `v0.5.2` | everyone | stable |
| `0.5.3-1` | `nightly-0.5.3-1` | who has Include nightly builds on | nightly |
| `0.5.1-8` | `v0.5.1-8` | everyone | stable |

A version with a number after the dash is a nightly, and leads to the stable
release of its version. The 0.5.1 line is older than that choice, so everyone
gets it, up to 0.5.2. Copies up to 0.5.1-7 would take `v0.5.3-1` for a stable
release, which is why a nightly's tag starts with `nightly-`: they can't read it
and go to 0.5.2. With the switch turned off again, a nightly stays until a newer
stable release is out. On GitHub a nightly after 0.5.2 is a prerelease, and
`latest` stays on the stable one.

### What's new

What each version brought is in the program: `assets/whats-new.md` has a part
for each, the newest first, as `## VERSION DATE`, `###` groups and `- ` points.
Over the versions that led to a stable release stands `# VERSION` with what
they brought together, in at most 15 points written by hand: what someone who
comes from the stable release before can do now, and where. Until that release
is out its name says what it is, such as `# 0.5.1 nightlies`. A fix for
something that was new in the same line stays out of it.

`whats_new.rs` shows the text as plain words, without a connection: in Settings,
What's new, with every version, and in the window that opens from the line that
follows an update. After an update that skipped versions their parts follow
there, down to the version that ran before (`updated_from` in `layout.json`);
a stable release has its summary instead.

For every version, before the build:

1. Add its part with its date, and bring the summary up to date. For a stable
   release, name the summary after it.
2. `scripts/release-notes VERSION` writes the start of its page on GitHub from
   the same text. It refuses a version without a part or a summary, as
   `scripts/package-release` and a test do.

What a release that isn't installed yet brings comes from its description on
GitHub: for a stable release that text, for a nightly the commits since the
previous nightly. `update::notes_of` makes plain lines of it: it leaves out the
Install section, the folded "Other changes", the link to the full comparison
and the footer, and it takes the `feat(scope):` before a commit line and the
`by @name in <sha>` after it off; a sentence that ends in "by itself" stays
whole. Only the newest stable release and the newest nightly keep their text in
memory. The release's page has the rest.

### Updating itself

A downloaded release's folder lists its files in `release-files.txt`, and
replaces them all with a newer release's (`src/update/folder.rs`). With
"Install updates automatically" on (the default), Yapfast downloads the
release outside calls, checks the signature of its sums and the archive's sum,
unpacks it beside the program and runs the new program's `--smoke-test`. A
line across the top then offers the restart; quitting puts it in place too.
When Yapfast ends without quitting, as at a sign-out or a shutdown, the next
start puts it in place before its window opens: a note beside the unpacked
files, written after their check, says that they are whole.

The swap renames every listed file aside and the new one in, the program last,
and notes it first, so that one cut off halfway is undone at the next start.
The new version is kept once its window has run for a few seconds. One that
ends badly before that is taken back out, and its tag is not tried again. When
nobody saw why it stopped, as after a power cut, it gets one more try.
Files the release didn't bring are never touched.

`scripts/package-release` makes the Windows ZIP and the Linux archive, their
sums and the signature.

### New tags

A setting added by an update shows a NEW tag until the person has been on its
page, and so does its section's entry in the list
(`crates/yapfast-core/src/new_tags.rs`). Each tagged setting is listed there,
in `NEW`, with the release it first shipped in.
A setting is new when that release is newer than the version the person's
`layout.json` counts as having met (`first_version`) and they haven't left its
section since; leaving the section or closing Settings saves it as seen
(`seen_new`). A fresh install has met every setting that exists, so it sees no
tags until an update brings a setting; a layout from before the tags existed
has met 0.3.0, so everything tagged since shows. Updating over several
releases without opening Settings shows what each one added.

To tag the next new setting, add its key, page and release to the list and
give its setting the key in `Key::tag` (`settings/catalog.rs`), which tags
its row; a test (`every_tagged_setting_has_its_tag`) fails if a listed
setting has no tag. Remove an entry once its release is old.

## Signing releases

Every release publishes `SHA256SUMS.txt.minisig`, a
[minisign](https://jedisct1.github.io/minisign/) signature of its sums, and
Yapfast installs nothing without it. The app carries two public keys,
`packaging/keys/stable.pub` and `packaging/keys/nightly.pub`, and takes a
release only under the key of its kind ([Newer releases](#newer-releases)). The
secret keys stay on the maintainer's machine and are never on GitHub. The signature's trusted comment is
`yapfast TAG SHA256SUMS.txt`, and the app requires the tag of the release it
is installing, so one release's signed sums can't stand in for another's.

The tests sign with their own keys in `src/update/testdata`.

## The app icon

`assets/icons/app/icon.svg` is Yapfast's icon: the logo in marigold, its dots in
on-accent ink, so it reads on a light taskbar as well as a dark one. The UI
keeps drawing `assets/icons/ui/logo.svg`.

On Linux the window's app ID is `io.github.yapfast.Yapfast` (`src/icon.rs`).
Wayland desktops show a window's icon only through the desktop entry of that
name, `packaging/linux/io.github.yapfast.Yapfast.desktop`;
`scripts/install-desktop-entry [EXECUTABLE]` installs it and the icon for
this user, running `target/release/yapfast` unless told otherwise. The
AppImage installs nothing, so Yapfast run from one writes the entry and the
icon to `~/.local/share` itself before it opens its window
(`src/desktop_entry.rs`), with Exec and TryExec naming the AppImage. It
rewrites them when the AppImage has moved, and leaves them alone when a package
has its own entry in `XDG_DATA_DIRS`, or an AppImage manager such as Gear Lever
made one that runs the same file. On X11 the window also carries the icon
itself. Notifications name the entry, so the notification server shows the
same name and icon.

On Windows, `build.rs` compiles `packaging/windows/yapfast.rc` with `llvm-rc`,
or the Windows SDK's `rc.exe` where there is none,
and links the icon into `yapfast.exe`, for Explorer and shortcuts; the window
loads it from there for its title bar and the taskbar, each at the size
Windows draws it. After changing `assets/icons/app/icon.svg`, run
`scripts/make-windows-icon` to regenerate `assets/icons/app/yapfast.ico`.
