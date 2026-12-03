#!/usr/bin/env bash
# The cargo runner for the ESP target (.cargo/config.toml). `cargo run` would
# flash without the rollback bootloader, leaving a board that can't roll back
# a bad update, so it stops here and points at make flash instead.
echo "error: use make flash, not cargo run." >&2
echo "make flash adds partitions.csv and the rollback bootloader:" >&2
echo "  make flash [OLED_CONTROLLER=sh1106|ssd1306] [PORT=...]" >&2
exit 1
