# Teleaf Native Shell

## Native desktop client (`teleaf`)

Extract the entire `teleaf-<version>-<platform>` archive. Launch `teleaf` on Linux (GTK 4.14+),
`teleaf.exe` on Windows, or `Teleaf.app` on macOS. (The standalone terminal client is distributed separately as `teleaf-tui`.) Keep the bundled
TDLib directory next to the executable. Use `--demo` for offline testing, or `--check` / `--version` without a
display, database or login. For example:

```sh
./teleaf --demo                         # Linux
./Teleaf.app/Contents/MacOS/teleaf --demo  # macOS
```

The Windows application icon is embedded in the EXE, and the macOS icon is
part of the app bundle. On Linux, to add Teleaf to your application menu,
put the extracted directory on your desktop session's PATH and copy the
contents of the bundled `share/` into `~/.local/share/`. The launcher and
scalable icon use the GTK application ID `com.yoisakiknd.teleaf`.

Tagged release archives include Teleaf's Telegram application credentials.
Manual preview builds and local builds without credentials require your own
API ID and hash for a new login. To keep a test login separate from
the TUI, set `TG_DATA_DIR` to a fresh, absolute directory before launching.

### Attachments and downloads (development builds)

Paste a Windows screenshot in the composer or use the clipboard button in the
attachment sheet. Bitmap screenshots are staged as lossless PNGs; choose the
original-file option to avoid JPEG conversion. The storage settings offer 1,
3 (default), or 6 simultaneous manual downloads. Up to 16 more can wait in
the current chat or topic. TDLib handles all per-file chunk scheduling.

## Building from source

Rust-only NSH frontend. From the workspace root:

```sh
cargo run --locked -p teleaf-nsh -- --demo
cargo test --locked -p teleaf-nsh
cargo build --release --locked -p teleaf-nsh
```

The demo uses the offline TDLib fixture, not an account directory. For a live
desktop session, install the pinned runtime with `python3 scripts/install-tdlib.py`
or set `TDLIB_PATH` to a compatible TDLib JSON library. Omit `--demo`.
The TUI and this app share the existing `tg-tui` directory and exclusive
session lock. Set `TG_DATA_DIR` to a separate directory for an isolated login.
Do not run two clients against one account directory.

Build with Rust 1.99. On Linux the native target needs GTK 4.14+ development
files and pkg-config. The default workspace members still exclude this crate.
The Cargo binary uses `AppSource::Rust(Root::of::<App>())`; `nsh.json` exposes
the same library root for NSH-generated runners. No JS entry or JS features.
Desktop notification delivery depends on OS permissions. In particular,
macOS UserNotifications needs an app bundle with a bundle identifier, not
just a bare executable launched from Cargo. Windows uses NSH's WinRT toast
backend, and Linux uses the freedesktop notification service over GIO.

## Chat controls

See the [native UI review](FRONTEND_REVIEW.md) for layout decisions and
the offline verification steps.

The desktop requests 1024 × 768 pt initially. On macOS and Windows it
restores its bounds (minimum 380 × 520) and starts pinned by default.
On Linux, the window manager controls placement, size and stacking. GTK
accepts tiles down to 320 × 360 pt and does not replay the previous tile's
geometry. Use `com.yoisakiknd.teleaf` for Wayland app ID or X11 WM_CLASS
rules. There is no in-app pin on GTK. The 44 pt title bar accounts for
native buttons on either side. Drag its empty part to move a floating window.
Sidebar preferences are remembered on all desktop platforms outside the demo.

At 640 pt or wider the desktop shows the chat list and conversation side by
side by default. Drag the divider to resize the list. Narrowing the window
preserves the preferred ratio and turns the list into a drawer. Click the
sidebar icon or press Cmd/Ctrl+B to switch to drawer mode or open the drawer.
Use the drawer's dock button or Settings → Appearance to restore automatic
split view. Click the avatar or title for details. At 932 pt or wider,
details or the emoji picker can occupy a third column without covering the
conversation. On phones, Back returns from a chat to the list.

Open Settings with the gear or Cmd/Ctrl+, to search preferences by category
or feature name. At 720 pt the full-window page stack switches to a centered
panel with categories and details side by side. Escape cancels a confirmation,
goes back a level or clears the search before closing settings. Changes
in the offline demo last only until the app exits.

The appearance preview uses the actual wallpaper and message text scale
(90–130%; click the percentage to reset). The native theme preference is
separate from the TUI palette. The notification privacy switch hides sender
and body text in new notifications, without overriding stricter per-chat
rules. On desktop the chosen downloads folder is the starting directory for
Save As, not a destination for automatic downloads.

The adaptive palette follows the system or the Settings override. Solid sage
(#a6d189) controls use dark ink (#142211). On light surfaces the accent text
is #346822. Proxy settings are also accessible before authentication.

On desktop Enter sends and Shift+Enter inserts a newline.
On phones Return inserts a newline. Tap the send arrow to send. Right-click
or hold the arrow to toggle silent sending. Hover over the smiley on desktop
to preview emoji, stickers and GIFs above the composer. Click or tap the
smiley to open the right sidebar. It fits beside the conversation when
there is room and overlays messages on narrower screens. The button next
to the close icon switches between a floating panel and the sidebar.
Emoji insert at the current text selection. Use the paperclip
for files, photos or the staging queue. Paste a screenshot or file in the
composer, or drop files over a chat, to review them and add a caption.

In development builds, select text and open **Aa** to apply formatting and
preview it before sending. With no selection, type between the inserted
markers. Prefix each quoted line with `> ` or use `>> ` for a collapsible
quote. Click masked text to reveal a spoiler, then click the plain text or
the hide button to cover it again. Click inline code or the copy button on
a code block to copy just the code where Telegram permits copying.

Click a message to check its copy permission before selecting its text. A
media spoiler and any spoilers in its caption are revealed independently.
The gallery skips covered items. If TDLib rejects a submission, Teleaf
restores the draft or offers recovery in the original chat and topic without
overwriting newer input. Attachment selection and captions are memory-only;
review or recover them before quitting.

Chats, forum topics and comment threads keep separate drafts, reply targets
and cursor positions. On reconnect or return to the foreground, Teleaf
retries unchanged draft writes that failed temporarily, not message sends.
If a different cloud version arrives while a write is pending or failed,
automatic retries stop. Check the other device before editing again: the
next edit submits the local version.

After a reconnect or a five-minute gap in focus or event processing, the
focused, online client drains pending updates before repairing the current
history window. It resumes interrupted reads or fills gaps from the last
known sent message (at most three 50-message pages per recovery). Scroll
forward or jump to the latest message for larger gaps. No polling timer,
network-type override or chat-message retransmission is involved.

After account identification, Teleaf checkpoints unsynced text drafts and
unconfirmed text submissions in the login directory (up to 16 entries and
512 KiB of text and quotes). The backup uses an account- and session-specific
key derived from the local database key. Protect the whole directory, including
the settings file. Logging out clears backups. A crash before a write finishes
can lose recent changes. Open the original conversation and check its history
before choosing restore or discard in the composer: a submission may already
have reached Telegram. Recovery alone never sends or syncs the text.

Desktop playback does not search for or launch FFmpeg. GIF, animated WebP,
APNG, TGS and WebM/VP9 stickers use built-in decoders. The WebM sticker
path decodes colour and alpha separately. Unsupported or damaged files
keep their poster when available. Telegram may send an MP4 as a GIF:
the timeline, picker and viewer use the system video player (muted and
looping; Space toggles playback in the viewer). Codec support varies by OS.

For a downloaded voice note, click Play, then click the progress bar to
seek. Click the same button to pause or resume. Only one note plays at a
time. Leaving the viewport or chat, opening the viewer or losing focus
stops playback. Ogg/Opus support depends on the system decoder. If it fails,
external playback is offered only when Telegram permits exporting the file.
View-once and timed media are not supported and stay out of the player.

Use Command on Apple platforms and Control elsewhere:

| Shortcut | Action |
| --- | --- |
| Cmd/Ctrl+K | Switch chats or search global messages (↑/↓, Enter) |
| Cmd/Ctrl+F | Search this chat or filter shared media |
| Cmd/Ctrl+, | Settings, proxies and storage |
| Cmd/Ctrl+B | Show or hide the chat list, including in a floating window |
| Cmd/Ctrl+Shift+B, Cmd/Ctrl+I, Cmd/Ctrl+U | Bold, italic, underline in the composer |
| Cmd/Ctrl+Shift+X, Cmd/Ctrl+Shift+P | Strikethrough, spoiler in the composer |
| Escape | Back out of the current dialog, form or selection |

Hover over a message to reveal quick actions. Click **+1** to send a
copy to the same chat or topic without replacing the current draft.
On narrow rows, use ⋯ or right-click the message. Shift+D repeats the
selected message when the text editor does not have focus. Telegram
permissions apply to every repeat.

Right-click the message text, caption or an individual album photo for
reactions, message details and available actions. On phones tap or hold
for a bottom sheet. Right-click a chat to open its details, search its
history, manage notifications, pin it, mark it read or unread, or archive it.
Bot keyboards and polls work
inline. A secondary click or hold on a sticker toggles its favorite state.
In the dark viewer, swipe horizontally at 100% or use ←/→ to change images.
Use the wheel, pinch or double-click to zoom, then drag to pan. Click the
percentage or press 0 to fit the image again.
Desktop quick search opens in the list or its drawer. Confirmations use centered cards. In-chat search stays
in the room. Click the magnifier again or press Escape to clear its results.
Non-covering overlays do not clear the media viewport.

## Ownership and wakeups

- `src/bridge.rs` stores one `CoreEngine` under the NSH owner. A bounded
  channel coalesces worker wakeups. The task races NSH's one-shot `timer_until`
  against worker updates and deadline changes. A deadline change alone only
  replaces the timer. The NSH engine sends mount batches to the native UI thread.
- `CoreDelta` bits have independent revision signals. Views borrow state
  synchronously, retaining IDs rather than copying the message window.
  `src/views/timeline/` uses keyed, recycling rows, measured heights and
  `on_viewable_items_change` rather than counting mounted overscan as visible.
  NSH 0.10.1 uses `key_at` for identity across prepends, `on_load_more_at_start`
  for history paging, and `follow_end` for sticking near the bottom. Receipt
  timing and media budgets remain in core.
- Core projects TDLib small chat/user photos and static custom emoji. Only
  visible IDs are reported (128 per report, up to 24 inline emoji thumbnails
  from the timeline); at most four priority-16 avatar
  downloads are in flight, separate from media and manual transfers. The
  independent LRU holds 64 × 96 × 96 × 4 bytes = 2.25 MiB of RGBA pixels.
  Background and low memory discard frames and pending decode results.
  Missing photos fall back to colored initials; online private peers have a
  status dot. The offline demo writes PNG files and exercises the same decoder.
- Albums use row index ranges, not copies of messages. At most ten small
  visible album tiles use the same decoder queue as media. The four-slot
  inline animation pool schedules frame deadlines only during playback.
- `ImageSrc::rgba` needs an owned buffer. The UI copies only a displayed
  frame from the borrowed core pixels, not the original full-size source.
  This is not zero-copy across the native image boundary. On drag release,
  the core updates the current view and requests a single crop through the
  same 1.5 Mpx preview pipeline, rather than keeping a second centered crop.
  Until it arrives the viewer reuses the last available frame of that file
  or its cached thumbnail. The core frame pool remains capped at 8 MiB.
  Large non-interlaced 8-bit RGB/RGBA PNGs without animation or EXIF are
  cropped and filtered from scanlines without retaining the source canvas.
  Desktop Save As creates a new file; mobile delegates to the system.
- `CoreBridge` observes NSH lifecycle changes. Background flushes drafts,
  stops animation and releases frames. No deadlines are armed while hidden.
  NSH 0.10.1 clears its image budget on native memory warnings. Eviction of
  a zero-byte entry signals `LowMemory` on the owner thread; the explicit
  `low-memory` host event also works. Safe areas plus reactive keyboard
  overlap implement keyboard avoidance without double-counting the home bar.

## Mobile build and TDLib integration (NSH 0.10.1)

From the workspace root, using Rust 1.99 and `nsh` on `PATH`:

```sh
rustup target add aarch64-apple-ios aarch64-linux-android
nsh check crates/teleaf-nsh
cargo check --locked -p teleaf-core --lib --target aarch64-apple-ios --no-default-features --features tdlib-static
cargo check --locked -p teleaf-nsh --lib --target aarch64-apple-ios
cargo check --locked -p teleaf-core --lib --target aarch64-linux-android
cargo check --locked -p teleaf-nsh --lib --target aarch64-linux-android
```

NSH generates an iOS executable and an Android `libnsh.so` cdylib that
import this crate as an rlib. Both mount `App` directly, without a desktop
window. Do not enable `standalone-mobile` in a generated runner: the runner
already defines the entry points. For **custom** hosts, check the alternate
crate types without emitting a linked app:

```sh
cargo rustc --locked -p teleaf-nsh --lib --features standalone-mobile --target aarch64-apple-ios --crate-type staticlib --profile check
cargo rustc --locked -p teleaf-nsh --lib --features standalone-mobile --target aarch64-linux-android --crate-type cdylib --profile check
```

For actual artifacts replace `--profile check` with `--release` and use the
appropriate SDK, linker and libraries below. The custom iOS entry point is
`void teleaf_ios_main(void)` (call once on the main thread); Android uses
NSH’s Java `AppActivity`, `Native.runRust` and `libnsh.so`. Prefer the CLI
for packaging, platform resources, linker flags and signing.

On a Mac with only Command Line Tools, the iOS **metadata check only** can
use `SDKROOT=$(xcrun --sdk macosx --show-sdk-path) IPHONEOS_DEPLOYMENT_TARGET=16.0`
as a command prefix for the shell check: NSH compiles its `os/log.h` helper
with those headers. This is not an iPhoneOS SDK or a link test. Never use
this fallback for distribution. Mobile TDLib is not installed by the
desktop packaging scripts. Obtain/build trusted TDLib **1.8.61** artifacts,
verify their hashes against your supplier/build records, and preserve the
TDLib, OpenSSL, zlib and C++ runtime licenses.

### iOS: static XCFramework

1. With Xcode, build TDLib’s JSON C interface for `iphoneos` arm64 and
   `iphonesimulator` arm64 + x86_64. Use static archives built for the same
   deployment target and platform. Merge TDLib’s JSON wrapper and its full
   internal archive closure (TD client, core, database, networking, utilities,
   generated API, etc.) into **one** `libtdjson.a` per slice. Do not rename a
   thin `libtdjson_static.a` that still needs other TD archives. Keep OpenSSL
   and zlib separate. Example with only TD archives in each `td/` directory:

   ```sh
   for slice in device simulator; do
     xcrun libtool -static -o "$slice/libtdjson.a" "$slice"/td/*.a
     xcrun lipo -info "$slice/libtdjson.a"
     xcrun nm -gU "$slice/libtdjson.a" | grep -E "_td_(create_client_id|send|receive|execute)$"
   done
   xcodebuild -create-xcframework -library device/libtdjson.a -library simulator/libtdjson.a -output tdjson.xcframework
   ```

2. Select the library directory named in `tdjson.xcframework/Info.plist`:
   `ios-arm64` on devices or `ios-arm64_x86_64-simulator` on simulators.
   Stage its `libtdjson.a` beside matching `libssl.a`, `libcrypto.a` and
   `libz.a` **outside** the signed XCFramework, for example:

   ```sh
   export TELEAF_TDLIB_IOS_LIB_DIR="$PWD/target/tdlib-ios/device"
   mkdir -p "$TELEAF_TDLIB_IOS_LIB_DIR"
   cp tdjson.xcframework/ios-arm64/libtdjson.a device/libssl.a device/libcrypto.a device/libz.a "$TELEAF_TDLIB_IOS_LIB_DIR/"
   nsh package crates/teleaf-nsh --target ios
   ```

   For a simulator, add the appropriate Rust target (`aarch64-apple-ios-sim`
   or `x86_64-apple-ios`), stage **all four** simulator archives in a separate
   directory, switch the variable and use `--target ios-simulator`. For
   devices supply `--sign` and `--profile` for installation. `TDLIB_LIB_DIR`
   is a lower-priority fallback. `teleaf-core/build.rs` also links libc++,
   Security and SystemConfiguration. With neither variable set, checking
   works but the final host must supply the symbols; do not link twice.

### Android: packaged JNI libraries

1. With the Android SDK/NDK, build shared `libtdjson.so` for arm64-v8a
   (`aarch64-linux-android`) and x86_64 (`x86_64-linux-android`, emulator).
   Use API 26-compatible objects and a 16 KiB page-compatible linker. Verify
   the four JSON exports with the NDK’s `llvm-nm -D --defined-only` and
   `DT_NEEDED` with `llvm-readelf -d`. For each ABI include its own matching
   `libc++_shared.so` and any other non-system dependencies (or statically
   link OpenSSL/zlib). Never mix ABIs or ship two different C++ runtimes.
2. For Gradle, put these files in `app/src/main/jniLibs/arm64-v8a/` and
   `app/src/main/jniLibs/x86_64/` alongside the matching NSH runner. For the
   NSH CLI, wrap the same files in an AAR (`jni/`, not `jniLibs/` inside it):

   ```sh
   out="$PWD/crates/teleaf-nsh/.nsh/tdlib"
   mkdir -p "$out/jni"
   for abi in arm64-v8a x86_64; do
     mkdir -p "$out/jni/$abi"
     cp "app/src/main/jniLibs/$abi/libtdjson.so" "app/src/main/jniLibs/$abi/libc++_shared.so" "$out/jni/$abi/"
   done
   # Also copy any other required non-system .so files into their ABI directories.
   echo '<manifest package="com.yoisakiknd.teleaf.tdlib" />' > "$out/AndroidManifest.xml"
   (cd "$out" && zip -r ../tdlib.aar AndroidManifest.xml jni)
   ```

3. For that local package, add `"android": {"libraries": [".nsh/tdlib.aar"]}`
   to `crates/teleaf-nsh/nsh.json` and run
   `nsh package crates/teleaf-nsh --target android --abi arm64-v8a,x86_64`.
   Check `unzip -l path/to/app.apk` for both `lib/<abi>/libnsh.so` and the
   TDLib libraries. Leave `TDLIB_PATH` unset: after optional overrides and
   sibling lookups the loader asks the app linker namespace for the bare
   soname `libtdjson.so`. No extraction to a desktop-style path is needed.

### Runtime contracts

- `TG_DATA_DIR` can specify an absolute private path. Otherwise NSH supplies
  app storage (`filesDir/nsh/<app id>` on Android); iOS also accepts
  `$HOME/Library/Application Support/teleaf` when no NSH directory is set.
  Gallery picks are bounded to one image at a time, longest side 2560 px.
  Mobile clipboard reads are requested from a worker and answered by the
  NSH owner. Local files use the iOS system share sheet or Android content URI.
- `src/tests/mobile.rs` runs each navigation, sheet, keyboard and reclamation
  scenario at 390×844 and 412×915. On devices, check the actual system IME,
  gallery, file sharing, notification permission, login, long scrolling,
  media send/receive, background/resume and low-memory behavior separately.
- Phase 4b **core contract only**: dispatch `Command::RegisterPushDevice`
  with `PushDeviceToken::Apns { device_token, is_sandbox }` or
  `PushDeviceToken::Fcm { token }` (encrypted FCM), and pass the complete
  JSON payload string to `Command::ProcessPushNotification`. Never log tokens,
  requests or payloads. Blank inputs are rejected, not treated as deregistration.
  OS token provisioning, remote callbacks, background delivery and tap routing
  still require an APNs/FCM-enabled host. Local notifications use NSH.

## Headless checks

`src/tests.rs` drives the demo through NSH, including Shift+Enter and Enter,
editing, attachments, visibility, preview gestures, low memory, background
and deadline rearming. A separate setup test passes an isolated directory
with deliberately incomplete credentials and checks the account lock,
pre-login proxy settings and local validation; it never attempts account login. `tests/virtual_list.rs`
checks culling, the start callback and anchor position after prepending to 500
variable-height rows. `tests/image.rs` checks local PNG/JPEG/WebP decode and
scaled image mount/unmount. These are model-level tests, not a measurement
of native scrolling frame times, CJK keyboard candidate handling or GPU memory.
See `../../MEMORY_BUDGET.md` for the macOS measurements and their scope.
`src/tests/parity.rs` exercises desktop commands, including an offline
stress test with 50 chat switches, 30 switcher cycles, 20 search jumps and
20 decoded preview cycles. It checks bounds, release and zero idle ticks.
Cross-target Cargo checks do not validate linked Windows/Linux apps, an
authenticated session, or mobile runners.
