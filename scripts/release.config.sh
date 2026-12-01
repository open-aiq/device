# shellcheck shell=bash
# Firmware settings for scripts/release.sh (sourced, not run).
#
# The crate version is what the device reports as FIRMWARE_VERSION, so it's
# set before the build. Release files, for each OLED controller: an OTA app
# image and a full flash image (bootloader + partition table + app) for a
# first USB flash at 0x0, plus SHA256SUMS.

COMPONENT=firmware
VERSION_FILES="Cargo.toml Cargo.lock"
CONTROLLERS="${CONTROLLERS:-sh1106 ssd1306}"
TARGET="xtensa-esp32s3-espidf"
ELF="target/$TARGET/release/device_rust"
PARTITIONS="partitions.csv"

preflight_extra() {
	command -v espflash >/dev/null 2>&1 || die "espflash not found (cargo install espflash)"
	# Mock builds embed Wi-Fi and device credentials; they must never be released.
	if env | grep -q '^MOCK_'; then
		die "MOCK_* variables are set; unset them so no credentials are built into the release"
	fi
	# These are compiled in too. A release must keep its settings and talk to
	# the default backend.
	[ -z "${WIPE_CONFIG_ON_BOOT:-}" ] ||
		die "WIPE_CONFIG_ON_BOOT is set; unset it so the release doesn't erase settings on every boot"
	[ -z "${BACKEND_BASE_URL:-}" ] ||
		die "BACKEND_BASE_URL is set; unset it so the release uses the default backend"
}

# Share the ESP-IDF download and the build cache with your checkout, so the
# worktree doesn't fetch and compile everything from scratch.
prepare_worktree() {
	mkdir -p "$1/.embuild" "$1/target"
	ln -s "$1/.embuild" "$2/.embuild"
	ln -s "$1/target" "$2/target"
}

bump_version() {
	python3 - "$1" <<'PY'
import re, sys
path = "Cargo.toml"
text = open(path).read()
# Only the [package] version (the first top-level `version =` line).
text, count = re.subn(r'(?m)^version\s*=\s*"[^"]*"', f'version = "{sys.argv[1]}"', text, count=1)
if count != 1:
    sys.exit("no package version line in Cargo.toml")
open(path, "w").write(text)
PY
	grep -q "^version = \"$1\"" Cargo.toml || die "could not set the version in Cargo.toml"
	cargo update --workspace --offline --quiet
}

build_artifacts() {
	local next="$1" out="$2" controller bootloader
	for controller in $CONTROLLERS; do
		echo "    $controller"
		OLED_CONTROLLER="$controller" cargo build --release
		bootloader="$(ls -t target/$TARGET/release/build/esp-idf-sys-*/out/build/bootloader/bootloader.bin 2>/dev/null | head -1)"
		[ -n "$bootloader" ] || die "bootloader.bin not found in the esp-idf-sys build output"
		# OTA app image: what the device downloads for an over-the-air update.
		espflash save-image --chip esp32s3 --partition-table "$PARTITIONS" \
			"$ELF" "$out/airmonitor-$next-$controller-ota.bin"
		# Full flash image for a first USB flash at 0x0.
		espflash save-image --chip esp32s3 --merge --skip-padding \
			--bootloader "$bootloader" --partition-table "$PARTITIONS" \
			"$ELF" "$out/airmonitor-$next-$controller-full.bin"
	done
}
