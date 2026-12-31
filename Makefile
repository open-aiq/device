HOST_TARGET ?= aarch64-apple-darwin
CARGO       ?= cargo
ESPFLASH    ?= espflash

# Toolchain pins, the one place to change them; CI reads them through
# `make toolchain:pins`. The firmware builds with the Xtensa "esp" toolchain
# that rust-toolchain.toml names (espup installs it). Host steps (format,
# tests, Clippy on the library) use a fixed stable Rust, here and in CI.
ESP_TOOLCHAIN  := 1.97.0.0
HOST_TOOLCHAIN := 1.99.1
HOST_CARGO      = RUSTUP_TOOLCHAIN=$(HOST_TOOLCHAIN) $(CARGO)
# Build and flash tools, installed by make init with cargo.
ESPUP_VERSION    := 0.17.1
LDPROXY_VERSION  := 0.3.5
ESPFLASH_VERSION := 4.7.0

# Firmware build configuration.
OLED_CONTROLLER ?= sh1106
DEVICE_TARGET   ?= xtensa-esp32s3-espidf
FIRMWARE        ?= target/$(DEVICE_TARGET)/release/device_rust

# OTA partition table and the ESP-IDF bootloader built with rollback support.
# espflash otherwise substitutes its own single-app table and bootloader.
PARTITIONS  ?= partitions.csv
# Newest build wins: stale esp-idf-sys output dirs may hold a bootloader without rollback.
BOOTLOADER  ?= $(shell ls -t target/$(DEVICE_TARGET)/release/build/esp-idf-sys-*/out/build/bootloader/bootloader.bin 2>/dev/null | head -1)
IMAGE       ?= target/$(DEVICE_TARGET)/release/device_rust.bin
FLASH_ARGS   = --partition-table $(PARTITIONS) $(if $(BOOTLOADER),--bootloader $(BOOTLOADER))

# Serial port for flashing and monitoring; espflash auto-detects it when unset.
PORT ?=
PORT_ARG := $(if $(PORT),--port $(PORT))

.PHONY: help init rustup\:check esp\:install toolchain\:check toolchain\:pins format\:fix format\:check test readme screens lint\:check lint\:fix check\:sh1106 check\:ssd1306 verify ci ci\:toolchain ci\:format ci\:readme ci\:workflows ci\:test ci\:lint ci\:firmware ci\:clean build build\:sh1106 build\:ssd1306 flash flash\:sh1106 flash\:ssd1306 image board\:info monitor release clean

## help: Show available commands
help:
	@echo "Available commands:"
	@echo ""
	@sed -n 's/^## //p' $(MAKEFILE_LIST) | awk '{ i = index($$0, ": "); if (i) printf "  %-20s %s\n", substr($$0, 1, i - 1), substr($$0, i + 2); else print "" }'

## init: Check rustup, then install the pinned Rust toolchains and the build tools (ldproxy, espflash)
init:
	@$(MAKE) --no-print-directory rustup:check
	rustup toolchain install $(HOST_TOOLCHAIN) --profile minimal --component rustfmt,clippy
	@$(MAKE) --no-print-directory esp:install
	$(HOST_CARGO) install --locked ldproxy@$(LDPROXY_VERSION) espflash@$(ESPFLASH_VERSION)
	@$(MAKE) --no-print-directory toolchain:check
	@echo "Ready. The first firmware build downloads ESP-IDF (about 1 GB), so give it a while."

## rustup:check: Check rustup is installed; it manages both pinned toolchains
rustup\:check:
	@command -v rustup >/dev/null 2>&1 || { \
		echo "error: rustup isn't installed. It installs and switches the pinned Rust toolchains."; \
		echo "Install it, then run make init again:"; \
		echo "  rustup (recommended): curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"; \
		echo "  mise:                 mise use -g rust   (sets up rustup for you)"; \
		echo "  Homebrew:             brew install rustup"; \
		exit 1; }
	@echo "rustup $$(rustup --version 2>/dev/null | awk '{print $$2}'), ready."

## esp:install: Install the pinned esp toolchain with espup, unless it's already there
esp\:install:
	@if rustc +esp --version 2>/dev/null | grep -qF "($(ESP_TOOLCHAIN))"; then \
		echo "esp toolchain $(ESP_TOOLCHAIN), already installed."; \
	else \
		$(HOST_CARGO) install --locked espup@$(ESPUP_VERSION) && \
		espup install --toolchain-version $(ESP_TOOLCHAIN) --targets esp32s3; \
	fi

## toolchain:check: Check the pinned Rust toolchains are installed (host and esp)
toolchain\:check:
	@rustc +$(HOST_TOOLCHAIN) --version >/dev/null 2>&1 || { \
		echo "error: host steps use Rust $(HOST_TOOLCHAIN), which isn't installed."; \
		echo "Run make init to install it (rustup toolchain install $(HOST_TOOLCHAIN))."; \
		exit 1; }
	@have="$$(rustc +esp --version 2>/dev/null)"; \
	case "$$have" in *"($(ESP_TOOLCHAIN))"*) ;; *) \
		echo "error: the firmware is pinned to the esp toolchain $(ESP_TOOLCHAIN), but rustc +esp is $${have:-missing}."; \
		echo "Run make init to install it (espup install --toolchain-version $(ESP_TOOLCHAIN))."; \
		exit 1 ;; esac
	@echo "Rust $(HOST_TOOLCHAIN) (host) and esp $(ESP_TOOLCHAIN), as pinned."

## toolchain:pins: Print the toolchain pins as key=value lines (CI reads them)
toolchain\:pins:
	@echo "host=$(HOST_TOOLCHAIN)"
	@echo "esp=$(ESP_TOOLCHAIN)"

## format:fix: Format all Rust sources
format\:fix:
	$(HOST_CARGO) fmt --all

## format:check: Check formatting without rewriting files
format\:check:
	$(HOST_CARGO) fmt --all -- --check

## test: Run host library tests — make test [HOST_TARGET=x86_64-unknown-linux-gnu]
test:
	$(HOST_CARGO) test --lib --target $(HOST_TARGET)

## readme: Check README.md is the link stub (src/readme.rs) — make readme [HOST_TARGET=...]
# Fails unless the real-README test actually ran: a renamed module or a cfg
# change would otherwise match no tests, and cargo exits 0.
readme:
	@out=$$($(HOST_CARGO) test --lib --target $(HOST_TARGET) readme:: 2>&1); \
	status=$$?; echo "$$out"; \
	test $$status -eq 0 || exit $$status; \
	echo "$$out" | grep -q '^test readme::readme_matches_the_template \.\.\. ok$$' \
	  || { echo "README check didn't run (readme::readme_matches_the_template)"; exit 1; }

## screens: Print every OLED screen as ASCII art, to check a layout without hardware
screens:
	$(HOST_CARGO) test --lib --target $(HOST_TARGET) -- --ignored --nocapture print_screens

## lint:check: Run Clippy on the host library and both OLED firmware builds
lint\:check:
	$(HOST_CARGO) clippy --lib --target $(HOST_TARGET) -- -D warnings
	OLED_CONTROLLER=sh1106 $(CARGO) clippy -- -D warnings
	OLED_CONTROLLER=ssd1306 $(CARGO) clippy -- -D warnings

## lint:fix: Apply Clippy's automatic fixes to the host library and firmware
lint\:fix:
	$(HOST_CARGO) clippy --fix --allow-dirty --allow-staged --lib --target $(HOST_TARGET)
	OLED_CONTROLLER=$(OLED_CONTROLLER) $(CARGO) clippy --fix --allow-dirty --allow-staged

## check:sh1106: Type-check the firmware for the SH1106 OLED
check\:sh1106:
	OLED_CONTROLLER=sh1106 $(CARGO) check

## check:ssd1306: Type-check the firmware for the SSD1306 OLED
check\:ssd1306:
	OLED_CONTROLLER=ssd1306 $(CARGO) check

## verify: Run format:check, readme, test, lint:check, and both OLED checks
verify:
	@$(MAKE) --no-print-directory format:check
	@$(MAKE) --no-print-directory readme
	@$(MAKE) --no-print-directory test
	@$(MAKE) --no-print-directory lint:check
	@$(MAKE) --no-print-directory check:sh1106
	@$(MAKE) --no-print-directory check:ssd1306

## ci: Run every CI step, as make release does: ci:toolchain, ci:format, ci:readme, ci:workflows, ci:test, ci:lint, ci:firmware (PRs online run all but ci:toolchain and ci:firmware)
ci:
	@$(MAKE) --no-print-directory ci:toolchain
	@$(MAKE) --no-print-directory ci:format
	@$(MAKE) --no-print-directory ci:readme
	@$(MAKE) --no-print-directory ci:workflows
	@$(MAKE) --no-print-directory ci:test
	@$(MAKE) --no-print-directory ci:lint
	@$(MAKE) --no-print-directory ci:firmware

## ci:toolchain: CI step: check the pinned Rust toolchains are installed
ci\:toolchain:
	@$(MAKE) --no-print-directory toolchain:check

## ci:format: CI step: check formatting
ci\:format:
	@$(MAKE) --no-print-directory format:check

## ci:workflows: CI step: check workflows build their JSON with jq
ci\:workflows:
	@bash scripts/check-workflow-json.sh

## ci:readme: CI step: check README.md is the link stub — make ci:readme [HOST_TARGET=...]
ci\:readme: readme

## ci:test: CI step: run the host library tests — make ci:test [HOST_TARGET=...]
ci\:test: test

## ci:lint: CI step: run Clippy on the host library — make ci:lint [HOST_TARGET=...]
ci\:lint:
	$(HOST_CARGO) clippy --lib --target $(HOST_TARGET) -- -D warnings

## ci:firmware: CI step: Clippy and a release build for each OLED — make ci:firmware [OLED_CONTROLLERS="sh1106 ssd1306"]
OLED_CONTROLLERS ?= sh1106 ssd1306
ci\:firmware:
	@for oled in $(OLED_CONTROLLERS); do \
		echo "==> $$oled"; \
		OLED_CONTROLLER=$$oled $(CARGO) clippy -- -D warnings || exit 1; \
		OLED_CONTROLLER=$$oled $(CARGO) build --release || exit 1; \
	done

## ci:clean: Run make ci from scratch: delete the build cache and ESP-IDF download first (slow; downloads ~1 GB)
ci\:clean:
	rm -rf target .embuild
	@$(MAKE) --no-print-directory ci

## build: Build release firmware — make build [OLED_CONTROLLER=sh1106|ssd1306]
build:
	OLED_CONTROLLER=$(OLED_CONTROLLER) $(CARGO) build --release
	@# A fixed path for the rollback bootloader, which espflash.toml points at.
	@cp "$$(ls -t target/$(DEVICE_TARGET)/release/build/esp-idf-sys-*/out/build/bootloader/bootloader.bin | head -1)" target/bootloader.bin

## build:sh1106: Build release firmware for the SH1106 OLED
build\:sh1106:
	@$(MAKE) build OLED_CONTROLLER=sh1106

## build:ssd1306: Build release firmware for the SSD1306 OLED
build\:ssd1306:
	@$(MAKE) build OLED_CONTROLLER=ssd1306

## flash: Build, flash, and monitor the device — make flash [OLED_CONTROLLER=sh1106|ssd1306] [PORT=/dev/cu.usbmodem*]
flash: build
	$(ESPFLASH) flash --monitor $(PORT_ARG) $(FLASH_ARGS) $(FIRMWARE)

## flash:sh1106: Build and flash firmware for the SH1106 OLED — make flash:sh1106 [PORT=...]
flash\:sh1106:
	@$(MAKE) flash OLED_CONTROLLER=sh1106

## flash:ssd1306: Build and flash firmware for the SSD1306 OLED — make flash:ssd1306 [PORT=...]
flash\:ssd1306:
	@$(MAKE) flash OLED_CONTROLLER=ssd1306

## image: Build the OTA app image (.bin) and print its size and SHA-256 for a release
image: build
	$(ESPFLASH) save-image --chip esp32s3 --partition-table $(PARTITIONS) $(FIRMWARE) $(IMAGE)
	@echo "size:   $$(wc -c < $(IMAGE) | tr -d ' ')"
	@echo "sha256: $$(shasum -a 256 $(IMAGE) | cut -d ' ' -f 1)"

## board:info: Print chip and flash size of the attached board (read-only)
board\:info:
	$(ESPFLASH) board-info $(PORT_ARG)

## monitor: Open the serial monitor without flashing — make monitor [PORT=...]
monitor:
	$(ESPFLASH) monitor $(PORT_ARG)

## clean: Delete build output, release files in dist/, and the ESP-IDF download in .embuild/ (the next build fetches it again)
clean:
	rm -rf target dist .embuild

## release: Cut release/vX.Y.Z, tag and draft the GitHub release; its PR into deploy ships it — make release version=<major|minor|patch|x.y.z> info="<1-3 words>" [commit=<sha>]
release:
	@RELEASE_VERSION="$(version)" RELEASE_INFO="$(info)" RELEASE_COMMIT="$(commit)" \
		bash scripts/release.sh

include scripts/cd.mk
