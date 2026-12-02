# Open AIQ firmware

Rust/ESP-IDF firmware for the ESP32-S3 Open AIQ monitor. Over Bluetooth the
monitor goes by `AirMonitor-XXXX`.

It reads a PMS5003 and SHT30,
renders three screens on a 128x64 I2C OLED, provisions over a passkey-secured
Nordic UART BLE service, persists configuration in NVS, uploads ten-minute
averages and important log events, and installs owner-approved OTA updates.

## Wiring

[`src/board.rs`](src/board.rs) is the source of truth for GPIO selection and
hardware initialization: shared I2C at 400 kHz, PMS5003 UART at 9,600 baud,
and active-low buttons with internal pull-ups.

| Device | Signal | ESP32-S3 GPIO |
| --- | --- | --- |
| OLED + SHT30 | SDA | 5 |
| OLED + SHT30 | SCL | 4 |
| PMS5003 | sensor TX -> ESP RX | 17 |
| PMS5003 | sensor RX <- ESP TX | 18 |
| Button | Right, active-low | 15 |
| Button | Left, active-low | 6 |
| Button | Pair, active-low (hold 3 s to pair) | 7 |
| Status LED | WS2812 data (v1.0 devkit / v1.1 devkit) | 48 / 38 |

These match the Proto2 carrier board (rev B and later). Older breadboard
builds used SDA 8, SCL 9, sensor TX 18, sensor RX 17, and buttons 4 (right)
and 5 (left).

The PMS5003 plugs in with a 4-wire cable (`TX RX VCC GND`), so its SET and
RESET pins aren't wired. The manual says a floating SET keeps the sensor
running (page 4), and the firmware puts it to sleep and wakes it with UART
commands (see [Sampling](#sampling)). GPIO 8 and 16, which drove SET and
RESET before, are free.

Power the OLED and SHT30 at 3.3 V and make sure the shared I2C bus has pull-ups.
The PMS5003 normally uses 5 V power; verify the module's UART logic levels.

At boot the firmware accepts an SHT30 at `0x44`/`0x45` and OLED at
`0x3C`/`0x3D`. Missing or ambiguous devices are logged without stopping other
services. Controller type cannot be inferred from its address.

## Sampling

I let the PMS5003 rest between short bursts, because its fan and laser wear
out with run time. The timing lives in
[`src/sensors/schedule.rs`](src/sensors/schedule.rs):

| Constant | Value | What it does |
| --- | --- | --- |
| `PMS_CYCLE_MS` | 5 min | One wake, warm-up, sample and sleep cycle; two per upload |
| `PMS_WARM_UP_MS` | 30 s | Frames are ignored while the fan settles (datasheet minimum) |
| `PMS_SAMPLE_MS` | 30 s | Every frame in this window is averaged, about 13 per burst |
| `CLIMATE_INTERVAL_MS` | 20 s | SHT30 reading and screen/BLE live refresh (`src/lib.rs`) |
| `UPLOAD_INTERVAL_MS` | 10 min | One averaged upload (`src/lib.rs`) |

The SHT30 is also read once right after boot, so the screen has temperature
and humidity within a second or so.

So the fan and laser run 60 s in every 5 minutes. Uploads only go out while
the sensor rests, so a burst is never split. While it rests, the screen keeps
the last burst's PM. If a burst brings no frames, PM shows as missing, a
`sensor` log event is recorded. There's no reset command, so the firmware
can't restart the sensor; it re-sends wake and active mode at every burst,
which brings back one that went quiet in passive mode.

After a few minutes asleep, the sensor can drop a command sent right after
wake and then stay silent. So I send wake, wait 100 ms, send it again, wait
100 ms, then send active mode. If nothing arrives within 5 s, the firmware
sends that again (up to 3 times a burst) and restarts the warm-up.

The commands come from the manual's Appendix II (page 15). Each is seven
bytes: `0x42 0x4d`, the command, two data bytes and a 16-bit sum of the rest.

| Command | Bytes | When |
| --- | --- | --- |
| Sleep | `42 4d e4 00 00 01 73` | End of each burst |
| Wake | `42 4d e4 00 01 01 74` | Boot and the start of each burst, twice, 100 ms apart |
| Active mode | `42 4d e1 00 01 01 71` | 100 ms after the second wake |

The sensor answers sleep and active mode with a short 8-byte reply (length
`4`), and wake with nothing.
The manual doesn't mention it, so the framer drops these instead of reading
them as a broken frame. The sensor keeps its power when only the ESP32
restarts, which is why boot sends wake too.

The manufacturer's manual is in [`docs/datasheets/`](docs/datasheets/), and
[The particle sensor](https://docs.air-iq.net/device/particle-sensor/) on the
docs site explains why I chose this timing, with sources.

## Screens

The buttons cycle three screens. Left goes back, right goes forward.

| Screen | Shows |
| --- | --- |
| AQI | The AQI as a large number, its band by name and on a six-step gauge, the feels-like temperature, and a WiFi icon (struck through when offline) |
| Readings | PM1.0, PM2.5 and PM10 in µg/m³, then temperature and humidity |
| Network | The WiFi name with signal bars, the IP address (or `Offline`), the last upload in words such as `Sent 2m ago` (or `Not set up yet`), and the firmware version |

The OLED has one colour, so the band shows as a name and a gauge: one box per
band, Good on the left, with the current one filled. The colour itself is on
the [status LED](#status-led). Band names and colours come from the shared
design tokens: `src/aqi/bands.g.rs` is generated by `make tokens:sync` in the
docs repository, so don't edit it by hand.

You'll see `Open AIQ` / `starting...` from power-on until WiFi has had its
first try, `warming up...` until the first particle burst lands, and
`Hold pair btn 3s` on a monitor that isn't set up yet. If the PMS5003 goes
quiet or its reads keep failing (LED fault code 1), the AQI screen says
`no PM reading` instead of `warming up...`. The font is ASCII only, so units
read `ug/m3` and `C`.

Changing a layout? `make screens` prints every screen as ASCII art on your
computer, no hardware needed. The tests in [`src/display/mod.rs`](src/display/mod.rs)
fail if anything is drawn off the screen or over something else.

## Status LED

The RGB LED is a diagnostics light. It shows what the board is
doing when you can't see the serial log, or when the screen itself is the
problem. When all is well, its heartbeat also carries the AQI band's colour. It's the onboard LED on the ESP32-S3-DevKitC-1.
The firmware drives GPIO 48 (DevKitC-1 v1.0) and GPIO 38
(DevKitC-1 v1.1) with the same signal, so it lights on either devkit. Keep
both pins free if you wire your own board.

It's kept dim on purpose, about 10% brightness. A background thread redraws it
about 30 times a second, so it keeps going during WiFi connects, uploads and
OTA downloads. The logic and its tests are in [`src/led/mod.rs`](src/led/mod.rs).

Only one pattern shows at a time. Higher rows win:

| Pattern | Meaning |
| --- | --- |
| White fade-in | The first 1.5 s after boot |
| Amber, slow breathing | Downloading or installing an update |
| Two green or two red flashes | Pairing worked, or didn't |
| Steady blue | A phone is connected (or the passkey is on screen) |
| Blue, slow breathing | Pairing window open, waiting for a phone |
| Red blinks, then a pause | A fault; count the blinks (below) |
| Yellow, 1 s on / 1 s off | Not provisioned yet |
| Dim white, slow breathing | PMS5003 warming up; frames don't count yet |
| Dim green, brighter tick per frame | PMS5003 sampling; each tick is a frame arriving |
| Dark, tiny blink every 5 s | PMS5003 resting; the firmware's alive and well. The blink is the AQI band's colour (below), or green before the first reading |

The heartbeat's colours follow the AQI bands. They're the shared band colours
with most of the white taken out, because pastels look nearly white on a dim
LED:

| AQI | Band | Heartbeat |
| --- | --- | --- |
| 0–50 | Good | Green |
| 51–100 | Moderate | Yellow |
| 101–150 | Slightly Unhealthy | Orange |
| 151–200 | Unhealthy | Red |
| 201–300 | Very Unhealthy | Purple |
| 301+ | Hazardous | Pink |

A red heartbeat is one short blink every 5 seconds. A fault is brighter,
longer blinks in a counted group, so the two don't look alike.

Fault codes. If there's more than one, you'll see the lowest:

| Blinks | Fault | Where to look |
| --- | --- | --- |
| 1 | PMS5003 silent: a whole burst with no frames, or reads failing | Its cable, 5 V power and the TX/RX pins |
| 2 | SHT30 missing, or its last read failed | I2C wiring and pull-ups |
| 3 | OLED not found at boot | The OLED's cable; reboot after fixing it |
| 4 | WiFi is set up but not connected | Router range, or the saved network |
| 5 | The backend didn't accept the last upload | The `upload failed http=` log line |
| 6 | A new update is running but not verified yet | Clears after the first good upload |

If the PMS5003 is sampling but the green never ticks, frames aren't arriving.
That usually points to its wiring, so you'll know before the burst ends and
code 1 appears.

## Build and quality gates

The default controller is SH1106:

```sh
OLED_CONTROLLER=sh1106 cargo build --release
OLED_CONTROLLER=ssd1306 cargo build --release
make format:fix
make verify
```

Need a fresh start? `make clean` deletes `target/`, `dist/` and `.embuild/`
(about 8 GB). The next build downloads ESP-IDF again, so it takes a while.
`make ci:clean` does the same for `target/` and `.embuild/`, then runs
`make ci`, so you know nothing cached is hiding a problem.

The Rust versions are pinned in the `Makefile`: `ESP_TOOLCHAIN` for the firmware
(installed by `espup`) and `HOST_TOOLCHAIN` for the host steps. CI reads the
same pins. You only need [rustup](https://rustup.rs): run `make init` once and
it installs both toolchains plus `ldproxy` and `espflash`. `make ci` checks
them again before anything else.

Use `HOST_TARGET=x86_64-unknown-linux-gnu` on Linux. `cargo fmt` rewrites source;
CI uses `cargo fmt -- --check`. Clippy uses `-D warnings`.

Online CI runs only the host steps (`ci:format`, `ci:test`, `ci:lint`) on PRs
into `main`. They need no ESP toolchain, so they're quick and don't trip over
large downloads. The firmware for both OLEDs is built on your Mac, by
`make ci` and `make release`. To build it online anyway, run the **Firmware
build** workflow from the Actions tab.

Flash only when hardware is attached:

```sh
make flash            # build, flash with partitions.csv + rollback bootloader, monitor
make board:info       # read-only: chip and flash size
```

Use `make flash` rather than `cargo run`. The cargo runner passes the partition
table but not the rollback bootloader, so a board flashed that way can't roll
back a bad update.

### Partition table and OTA

[`partitions.csv`](partitions.csv) holds two 1.94 MiB OTA app slots (`ota_0`,
`ota_1`) and fits any ESP32-S3 module with 4 MiB of flash or more. `nvs` keeps its
default offset, so provisioning survives the switch. Moving from the old
single-app table needs **one USB flash** with `make flash`, which passes
`--partition-table partitions.csv` and the ESP-IDF bootloader built with
`CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE`. After that, updates arrive over the air.
Plain `espflash flash` without these flags substitutes espflash's own table and
bootloader.

`make image` writes the OTA image (`target/xtensa-esp32s3-espidf/release/device_rust.bin`)
and prints the size and SHA-256 that a firmware release is published with.

### Releases

`main` only takes PRs, and nothing on it ships by itself. A release is a
branch: `make release` cuts `release/vX.Y.Z`, and merging its PR into `deploy`
ships it.

```sh
make release version=patch info="PMS wake"
make release version=0.4.7 info="PMS wake" commit=abc1234   # an older commit on main
```

Everything is built on your Mac:

1. **Checks.** You're on `main`, the commit is on `origin/main` and holds
   everything already on `deploy`, the version is new and higher, and its
   major.minor is in the docs
   [version registry](https://docs.air-iq.net/versions.json). A new major or
   minor has to be registered there first. `info` is the 1-3 word label on the
   releases page.
2. **A release branch.** A temporary worktree at that commit, on
   `release/vX.Y.Z`, with `deploy` merged in so the PR merges cleanly. Your
   checkout and its uncommitted work aren't touched.
3. **Build.** The crate version (what a monitor reports as its firmware version) is set, then `make ci`, then both OLED builds. It refuses to run with `MOCK_*`, `WIPE_CONFIG_ON_BOOT` or `BACKEND_BASE_URL` set, so no development settings end up in a release.
4. **Tag and draft.** One commit, `Release vX.Y.Z: <info>`, and an annotated
   tag. Branch and tag are pushed together, and a draft GitHub release gets
   the files plus `SHA256SUMS`.

Actions then opens the PR into `deploy`, and its `release-guard` check makes
sure it's a clean release. Merge it with **Create a merge commit**: that
publishes the release, registers the sh1106 OTA image with the backend so owners can approve the update (ssd1306 images are still registered by hand, since the backend keeps one image per version), and tells the docs site, which lists the release
with its label. To drop a release, close the PR instead; the tag stays, so the
next release takes a higher version.

Each release carries, per controller:

| File | What it's for |
| --- | --- |
| `airmonitor-<version>-<controller>-ota.bin` | The app image a monitor downloads for an over-the-air update |
| `airmonitor-<version>-<controller>-full.bin` | Bootloader, partition table and app in one, for a first USB flash at `0x0` |
| `SHA256SUMS` | Checksums for every image |

Every stage runs through make, so Actions and your Mac run the same
thing. `make release` runs the full `make ci`, firmware builds included,
and PRs into `main` run its host steps online (`make ci:<step>` runs one
step). The release reuses your build cache; `CLEAN=1 make release` builds
from scratch instead, downloading ESP-IDF again. After
the tag, Actions runs the `make cd:*` targets from
[`scripts/cd.mk`](scripts/cd.mk); `make help` lists them.

Once a release ships, Actions merges `deploy` back into `main`
(`make cd:backmerge`), so `main` has the release commit and the next
release merges cleanly. Its message carries `[skip ci]`, so CI doesn't run
again on code it already checked.

`DRY_RUN=1 make release ...` runs every step up to the tag, then throws it
away. [`scripts/release.sh`](scripts/release.sh) is the same in every Open AIQ
repository; this one's settings and build steps are in
[`scripts/release.config.sh`](scripts/release.config.sh). It needs an
authenticated [`gh`](https://cli.github.com) CLI.

## Serial buttons

The `serial-buttons` cargo feature (on by default) lets the serial console stand
in for the physical buttons. With `make monitor` open, type a line and press Enter:

| Line | Same as |
| --- | --- |
| `BTN:PAIR` | Holding the pair button for 3 s (opens pairing mode) |
| `BTN:LEFT` / `BTN:RIGHT` | Left / right button |
| `BTN:HELP` | Prints the list |

Both the UART0 console and the native USB-Serial-JTAG port are read. Build with
`--no-default-features` to remove the feature; that also removes the
[self-test](#self-test), which uses the same console.

## Self-test

The same console runs an on-device check of the hardware. It's handy after
building a board, or when a reading looks wrong and you want to know which
part is to blame. Type one of these and press Enter:

| Line | What it checks | Takes |
| --- | --- | --- |
| `TEST:ALL` | Everything below, in this order | About 1 min |
| `TEST:I2C` | The SHT30 and OLED each answer at one address | Instant |
| `TEST:SHT30` | Three reads with good checksums and room-like values | 2 s |
| `TEST:PMS` | Wake, 5 s of good frames, sleep (5 s quiet), wake again | Up to 30 s |
| `TEST:OLED` | Every pixel on, two checkerboards, then a border with `TOP LEFT` | 6 s |
| `TEST:LED` | Red, green, blue, then white | 6 s |
| `TEST:BUTTONS` | 2 s with nothing pressed, then asks you to press right, left and pair in turn | Up to 30 s |

Each result prints as a `SELFTEST` line with `PASS`, `FAIL` or `SKIP`, then a
summary. The OLED and LED can't see themselves, so those checks pass once
everything is drawn; watch the board and trust your eyes. A button nobody
presses within 10 s is a `SKIP`, not a failure. A button that reads pressed
for under 30 ms counts as a glitch and fails `button glitches`, which usually
means a noisy pin or a bouncy switch.

The main loop pauses while a test runs, and the PMS5003 goes back to its duty
cycle afterwards. Test frames never reach the uploaded average.

## Provisioning over BLE

The device is `AirMonitor-XXXX` (last two MAC bytes) and exposes the Nordic UART
Service:

| UUID | Role |
| --- | --- |
| `6E400001-B5A3-F393-E0A9-E50E24DCCA9E` | Service |
| `6E400002-B5A3-F393-E0A9-E50E24DCCA9E` | RX: phone writes commands |
| `6E400003-B5A3-F393-E0A9-E50E24DCCA9E` | TX: device notifies replies |

### Pairing mode and security

BLE is **off by default**. Hold the pair button for 3 seconds to start
advertising for 5 minutes. Boards without one (like a breadboard build) can
wire a button from GPIO 7 to GND, or type `BTN:PAIR`. The OLED shows `PAIRING` and a countdown.

- **Authenticated pairing.** RX and TX require an encrypted, MITM-authenticated
  link: LE Secure Connections with passkey entry, using IO capability
  `DisplayOnly`.
- **Passkey.** Each pairing window gets a fresh random 6-digit passkey. When a
  phone starts pairing, the passkey is shown on the OLED and printed to the
  serial log as `BLE PAIRING PASSKEY: 123 456`. It is never uploaded.
- **Bonds.** Bonds persist in NVS (at most 3), so a paired phone reconnects
  without a passkey. It still needs pairing mode to find the device.
- **Window.** While a phone is connected, the window stays open until 10
  minutes without commands. After a disconnect, advertising continues for 60
  seconds so bonding reconnects succeed, then BLE stops.
- **Factory reset.** `CLEAR` wipes provisioning and all bonds.

### Commands

Commands are newline-terminated text, in any letter case (`info` works like
`INFO`; setter values keep their case). Replies are newline-terminated lines sent
as notifications of up to `MTU - 3` bytes (MTU 247 is requested; 20-byte chunks
at the default MTU). Clients must reassemble notifications until `\n`. Secrets
are never echoed: a line that isn't a command gets `ERROR:UNKNOWN_COMMAND`, and
its text is dropped.

Two more errors can come back for any line:

- `ERROR:COMMAND_TOO_LONG`: more than 512 bytes arrived without a newline. The
  buffer is cleared.
- `ERROR:INVALID_UTF8`: the line isn't valid UTF-8. Lines around it still run.

| Command | Reply |
| --- | --- |
| `PING` | `PONG` |
| `STATUS` | `WiFi: connected IP: <ip>`, or `WiFi: disconnected IP: 0.0.0.0` |
| `INFO` | `INFO_BEGIN`, `FW:<ver>`, `MAC:<hex>`, `DEVID:<id>`, `DEVKEY_SET:0/1`, `WIFI:connected/disconnected`, `SSID:<ssid>`, `IP:<ip>` (`IP:0.0.0.0` when offline), `LAST_UPLOAD:<http>,<secs ago>` or `LAST_UPLOAD:none`, `INFO_END` |
| `SCAN` | `SCAN_BEGIN`, `NET:<rssi>,<open/secured>,<ssid>` (strongest first, at most 15; SSID may contain commas), `SCAN_END`. If the scan fails: `SCAN_BEGIN`, `ERROR:SCAN`, `SCAN_END` |
| `SSID:<name>` / `PASS:<secret>` | `OK: SSID set to <name>` / `OK: password set` |
| `LAT:<deg>` / `LON:<deg>` | `OK: LAT set to <6dp>` / `OK: LON set to <6dp>`; `ERROR:INVALID_LAT` / `ERROR:INVALID_LON` if it isn't a coordinate |
| `DEVID:<dev_...>` / `DEVKEY:<sk_...>` | `OK: DEVID set to <id>` / `OK: device key set` |
| `SAVE` | `SAVE_BEGIN`, then `WIFI_CONNECTING` and `SAVE_OK` + `IP:<ip>` or `SAVE_FAILED:WIFI`; or `SAVE_FAILED:STORAGE` with no `WIFI_CONNECTING`; then `SAVE_END` |
| `LOAD` | `LOAD_BEGIN`, `SSID:`, `PASS_SET:0/1`, `LAT:`, `LON:`, `DEVID:`, `DEVKEY_SET:0/1`, `LOAD_END` |
| `READ` | `READING:{json}` with the latest 20 s sample (PM from the latest burst), or `ERROR:NO_READING` |
| `LIVE:ON` / `LIVE:OFF` | `OK: live on/off`; while on, `READING:{json}` after every sample until disconnect |
| `OTA:CHECK` | `OK: ota check`, then one of: `OTA:NONE` (nothing to install, or a new image is still being verified), `OTA:STARTING <ver>`, or `OTA:FAILED` (WiFi is down, or the check failed). After `OTA:STARTING`, a second line can follow: `OTA:NONE` if the job was cancelled, or `OTA:FAILED` if the install failed. A good install reboots instead |
| `CLEAR` | `CLEARED all stored config` (also removes BLE bonds), or `ERROR:STORAGE` if the wipe failed |

`READING` JSON uses the same field names as the upload, flattened:
`{"pm1_0":3,"pm2_5":12,"pm10_0":18,"aqi":57,"temperature":24.5,"humidity":40.0,"heat_index":24.9,"uptime_ms":123456}`.
Fields are `null` while a sensor is missing.

Setters change RAM only; `SAVE` persists them and reconnects WiFi. Credentials
are written to NVS even when `SAVE_FAILED:WIFI` is returned.

The config lives in NVS namespace `config` as one JSON record (key `cfg`), so a
power cut can't leave half a config saved. Firmware 0.4.5 and earlier used one
key per setting. On the first boot after an update, those keys are copied into
the record. They're kept and refreshed on every `SAVE`, so a rollback to older
firmware still finds its settings. If a value can't be read, the monitor starts
without it and logs a `config` event, and you can set it up again over BLE.

## Backend communication

All device requests send `X-Device-ID`, `X-Device-Key` and
`X-Firmware-Version` (`CARGO_PKG_VERSION`) to `BACKEND_BASE_URL`.

| Request | When |
| --- | --- |
| `POST /data` | Every 10 minutes with the averaged reading (first upload after the first burst, about a minute after boot). It needs at least one PM frame and one SHT30 reading in the window; without both, nothing is sent |
| `POST /device/logs` | See [Device logs](#device-logs) |
| `GET /device/ota` | After each successful upload, or on `OTA:CHECK` |
| `POST /device/ota/status` | During an update: `downloading` (at 0 % and about every 25 %), `installing`, `succeeded`, `failed` |

A `POST /data` body looks like this. `location` is left out until a location
is set:

```json
{"pms_data":{"pm1_0":3,"pm2_5":12,"pm10_0":18,"provider":"pms5003"},"aqi":57,"temperature_data":{"temperature":24.5,"humidity":40.0,"heat_index":24.9,"provider":"sht30"},"location":{"lat":24.8607,"lon":67.0011,"provider":"mobile"}}
```

### Device logs

WARN and ERROR records, plus important events logged with `event!("tag", ...)`,
are kept in a 64-entry RAM ring buffer. Events include boot with reset reason,
WiFi, upload failures, BLE pairing, provisioning and every OTA step. They are
uploaded in batches of at most 50:

```json
{"entries":[{"level":"warn","tag":"wifi","message":"reconnect failed: ...","uptime_ms":183000,"boot_count":12,"ts":1793700000}],"dropped":0}
```

They're sent once WiFi is up after boot and again after each provisioning
`SAVE`, after each successful upload, and right before an OTA reboot, failure
report or rollback. Entries leave the buffer only after a 2xx answer.

`ts` is SNTP Unix time and is omitted until the clock syncs. `boot_count` is
stored in NVS namespace `sys`, so `CLEAR` does not reset it. Never log secrets:
log entries are uploaded.

### OTA updates

1. The owner approves an update in the mobile app.
2. `GET /device/ota` returns
   `{"data":{"job_id","version","url","sha256","size","status"}}`, or
   `{"data":null}` when nothing is approved.
3. The device streams the image over HTTPS into the inactive slot, checking size
   and SHA-256. It reports `downloading` progress, activates the slot, reports
   `installing` and reboots. If any `downloading` report returns 409, the job
   was cancelled: the device stops, keeps its current image and answers a
   waiting phone with `OTA:NONE`.
4. The new image stays pending-verify until its first successful upload, which
   needs WiFi and both sensors. It then marks itself valid and reports
   `succeeded`. If that hasn't happened within 5 minutes of boot, the firmware
   marks the image invalid and reboots into the old one; if it crashes or resets
   before then, the bootloader rolls back on the next boot. The old image then
   reports `failed: rolled back to <ver>`.

The OLED shows the progress as `NN%` over `Updating, keep power` during the
download; BLE and sampling pause.

An empty NVS can be seeded in a development build without committing secrets:

```sh
MOCK_WIFI_SSID=... MOCK_WIFI_PASSWORD=... \
MOCK_DEVICE_ID=dev_... MOCK_DEVICE_KEY=sk_... \
MOCK_LAT=24.8607 MOCK_LON=67.0011 cargo build
```

Set `WIPE_CONFIG_ON_BOOT=1` only for a deliberate reset build. Mock values are
compiled into that binary and must not be distributed. `BACKEND_BASE_URL`
defaults to `https://api.air-iq.net/api/v1`. HTTPS uses ESP-IDF's embedded CA
bundle.

## Manual hardware acceptance

For each OLED controller build:

1. Run `TEST:ALL` (see [Self-test](#self-test)), pressing each button when
   asked, and check there's no `FAIL`.
2. Confirm the expected OLED and SHT30 addresses in the boot log.
3. Confirm temperature and humidity samples every 20 seconds, and that the
   PMS5003 logs `awake, warming up` every 5 minutes, then `asleep after N
   frames` 60 seconds later (N is about 13) with the fan audibly stopping.
4. Confirm `Open AIQ` shows from power-on, and that buttons (or `BTN:LEFT` /
   `BTN:RIGHT`) cycle the AQI, readings, and network screens without bounce.
   Check the WiFi icon is struck through with the router off, and that the
   resting heartbeat matches the AQI band's colour.
5. Confirm BLE is not advertising until `BTN:PAIR` or a 3 s pair-button hold. Confirm
   writes before passkey pairing are rejected, and that the passkey shown on
   the OLED or serial log pairs.
6. Exercise `PING`, fragmented commands, `INFO`, `SCAN`, `LIVE:ON`, `LOAD`,
   `SAVE`, and `CLEAR` (bonds removed) over BLE.
7. Verify bad WiFi credentials leave BLE available, then provision valid ones.
8. Verify an authenticated upload returns HTTP 201 and survives a reboot.
9. Disconnect each sensor in turn and verify other services keep running.
   With the PMS5003 unplugged, the AQI screen shows `no PM reading` after the
   first burst.
10. Publish a newer release, approve it in the app and verify `succeeded`.
    Verify that a wrong `sha256` is rejected without switching slots, that a
    panicking image rolls back and reports `failed`, and that an image that
    can't upload rolls itself back after 5 minutes.
