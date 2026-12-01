# Starstar printer sensor firmware

This standalone Rust crate targets the Seeed Studio XIAO ESP32-S3. The entry
point initializes the ESP32-S3 HAL and idles. The Grove Vision AI V2 uses
Seeed's SSCMA firmware for camera bring-up, with the Raspberry Pi camera
connected to the Grove's CSI port. A development computer records images
and audio during bench tests.

## Build

Install the Espressif Xtensa Rust toolchain with [espup](https://github.com/esp-rs/espup)
and load the environment it generates (typically `source ~/export-esp.sh`
on Linux). The locked dependencies require Rust
1.95 or newer. The build was checked with Espressif Rust 1.97.0 and targets
`xtensa-esp32s3-none-elf`.

From the repository root:

```sh
cd firmware/xiao-esp32s3
cargo +esp build --locked --release
```

Run Cargo from this directory so it picks up the local target and linker
configuration. The ELF is at
`target/xtensa-esp32s3-none-elf/release/starstar-sensor-xiao-esp32s3`.
The stub idles after initialization. Use a serial monitor to check the
bootloader output and look for repeated resets when validating the board.

To flash the base 8 MB XIAO once it arrives, identify its serial port and
substitute that path below. Use the XIAO's USB connection with the Grove
disconnected for this first test. [espflash documentation](https://github.com/esp-rs/espflash/tree/main/espflash)

```sh
espflash flash --chip esp32s3 --flash-size 8mb --port /dev/ttyACM0 --monitor \
  target/xtensa-esp32s3-none-elf/release/starstar-sensor-xiao-esp32s3
```

- [Hardware, wiring, and vendor references](../../docs/research/2026-11-30-printer-sensor-hardware.md)
- [Bring-up, Starstar integration, and detection experiment](../../docs/superpowers/plans/2026-11-30-printer-sensor.md)
