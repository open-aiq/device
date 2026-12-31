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
# CLEAN=1 make release skips this and builds from scratch in the worktree,
# downloading ESP-IDF again (slow, but nothing cached can hide a problem).
prepare_worktree() {
	if [ "${CLEAN:-0}" = 1 ]; then
		echo "==> CLEAN=1: building from scratch, without your build cache"
		return 0
	fi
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
		# espflash.toml points every espflash call at target/bootloader.bin,
		# so put the rollback bootloader there, as `make build` does.
		cp "$bootloader" target/bootloader.bin
		# OTA app image: what the device downloads for an over-the-air update.
		espflash save-image --chip esp32s3 --partition-table "$PARTITIONS" \
			"$ELF" "$out/airmonitor-$next-$controller-ota.bin"
		# Full flash image for a first USB flash at 0x0.
		espflash save-image --chip esp32s3 --merge --skip-padding \
			--bootloader "$bootloader" --partition-table "$PARTITIONS" \
			"$ELF" "$out/airmonitor-$next-$controller-full.bin"
	done
}

# make cd:deploy: offer a published release over the air by registering its
# OTA image for each OLED controller with the backend (POST
# /firmware/releases), which matches them to each monitor's screen. It uses
# the release's own files and never builds; registering one twice is fine.
#
# Needs FIRMWARE_PUBLISH_TOKEN (the backend's). BACKEND_API_URL overrides
# https://api.air-iq.net/api/v1.
deploy_release() {
	local tag="$1" work="$2" controller image repo api notes failed=""
	[ -n "${FIRMWARE_PUBLISH_TOKEN:-}" ] || die "FIRMWARE_PUBLISH_TOKEN is not set"
	api="${BACKEND_API_URL:-https://api.air-iq.net/api/v1}"
	repo="$(gh repo view --json nameWithOwner --jq .nameWithOwner)"
	gh release download "$tag" --dir "$work" --pattern '*-ota.bin' --pattern SHA256SUMS
	# Check every image before registering any.
	for controller in $CONTROLLERS; do
		image="airmonitor-$tag-$controller-ota.bin"
		(cd "$work" && grep " $image\$" SHA256SUMS | shasum -a 256 --check) ||
			die "$image doesn't match its SHA256SUMS"
	done
	notes="$(gh release view "$tag" --json body --jq .body | head -c 4000)"
	# One failure doesn't stop the other screen's image.
	for controller in $CONTROLLERS; do
		register_image "$tag" "$controller" || failed="$failed $controller"
	done
	[ -z "$failed" ] || die "could not register $tag for:$failed"
}

# Registers one OTA image. Uses deploy_release's work, repo, api and notes.
register_image() {
	local tag="$1" controller="$2" image="airmonitor-$1-$2-ota.bin" status
	jq -n \
		--arg version "${tag#v}" \
		--arg screen "$controller" \
		--arg url "https://github.com/$repo/releases/download/$tag/$image" \
		--arg sha256 "$(shasum -a 256 "$work/$image" | cut -d' ' -f1)" \
		--argjson size "$(wc -c <"$work/$image" | tr -d ' ')" \
		--arg notes "$notes" \
		'{version: $version, screen: $screen, url: $url, sha256: $sha256, size: $size, notes: $notes}' \
		>"$work/body.json" || return 1
	status="$(curl --silent --show-error --output "$work/response.json" --write-out '%{http_code}' \
		--request POST "$api/firmware/releases" \
		--header "Authorization: Bearer $FIRMWARE_PUBLISH_TOKEN" \
		--header 'Content-Type: application/json' \
		--data @"$work/body.json")" || return 1
	case "$status" in
		2??) echo "Registered $tag ($controller) for over-the-air updates" ;;
		409) echo "$tag ($controller) was already registered" ;;
		*)
			cat "$work/response.json" >&2
			echo "the backend answered $status for $controller" >&2
			return 1
			;;
	esac
}
