# Seeed Studio Grove Vision AI V2 + XIAO ESP32-C6

Hardware and software reference for the **Seeed Studio Grove Vision AI Module V2** paired with a **Seeed Studio XIAO ESP32-C6** and a CSI camera module, intended for onboard 3D printer failure detection (spaghetti, blob of death, nozzle clogs, bed crashes, etc.) integrated with `starstar`.

For the ESP32-S3 build, see the [hardware research](research/2026-11-30-printer-sensor-hardware.md) and the [printer sensor plan](superpowers/plans/2026-11-30-printer-sensor.md).

---

## 1. System Architecture

| Component | Role |
| :--- | :--- |
| **Grove Vision AI V2** | Edge AI compute node (Himax WiseEye2 HX6538 + Arm Ethos-U55 NPU). Captures frames from the CSI camera and audio from the onboard PDM microphone, runs quantized vision/audio ML models locally, and reports structured results. |
| **XIAO ESP32-C6** | Network & host controller (Wi-Fi 6 / BLE 5.3 / IEEE 802.15.4). Plugs directly into the Vision AI V2's 2×7 XIAO header, queries inference results over I2C or UART using the SSCMA AT protocol, and sends monitoring observations to `starstar` over Wi-Fi. |
| **CSI Camera Module** | Standard 15-pin Raspberry Pi–style CSI camera (must use a supported sensor such as **OV5647**; see [Camera Compatibility](#31-camera-compatibility--cable-orientation)). |

---

## 2. Hardware Specifications

### 2.1 Grove Vision AI Module V2

- **SoC:** Himax WiseEye2 **HX6538**
  - **Big Core:** Arm Cortex-M55 @ up to 400 MHz (with Arm Helium MVE vector extensions)
  - **Little Core:** Arm Cortex-M55 @ up to 150 MHz
  - **NPU:** Arm **Ethos-U55** microNPU @ up to 400 MHz (supports INT8 quantized TFLite models compiled with Arm Vela)
- **Memory & Storage:**
  - Internal SRAM: up to **2.4 MB** configurable system SRAM (+ 64 KB Boot ROM)
  - External Flash: **16 MB** (133 MHz) — firmware occupies lower flash; ML models are typically flashed starting at `0x200000` (up to ~14 MB available)
  - Removable Storage: Onboard **MicroSD** card slot (SD/SDIO host, DS mode up to 25 MHz) for local image/audio dataset logging
- **Sensors & Peripherals:**
  - **Camera Interface:** 15-pin MIPI-CSI connector (Raspberry Pi camera form factor)
  - **Microphone:** Onboard digital **PDM MEMS microphone** (`MSM261D3526H1CPM`)
  - **USB:** USB Type-C (power, serial console, Xmodem flashing, SenseCraft AI web preview)
  - **Expansion:** 2×7 **XIAO-compatible header** + 4-pin **Grove I2C connector**
  - **Wireless:** None onboard (delegated to the attached XIAO ESP32-C6)

### 2.2 XIAO ESP32-C6

- **SoC:** Espressif **ESP32-C6**
  - **HP Core:** 32-bit RISC-V @ up to 160 MHz
  - **LP Core:** 32-bit RISC-V @ up to 20 MHz
- **Memory:** 512 KB SRAM, 4 MB on-chip Flash
- **Wireless:**
  - 2.4 GHz **Wi-Fi 6** (802.11ax, backward-compatible with 802.11b/g/n)
  - **Bluetooth 5.3 / BLE**
  - **IEEE 802.15.4** (Thread / Zigbee 3.0 / Matter-ready)
  - Onboard ceramic antenna + U.FL external antenna connector
- **Power:** 3.3 V logic, 5 V USB-C input, onboard 3.7 V LiPo charging circuit; ~15 µA deep sleep
- **Form Factor:** 21 × 17.8 mm (11 digital/PWM edge pins `D0`–`D10`, 7 ADC-capable)

---

## 3. Assembly, Pinout & Hardware Gotchas

### 3.1 Camera Compatibility & Cable Orientation

> **Important:** Sensor driver support on the Himax WiseEye2 is strict.

- **Supported:** **OV5647** modules (Raspberry Pi Camera v1 / Seeed OV5647-62, OV5647-67, OV5647-160 FOV). Native ISP and sensor initialization drivers are built in.
- **Not Supported Out-of-the-Box:** **Sony IMX219** (Raspberry Pi Camera Module v2) and IMX477/IMX708 sensors lack native drivers on the HX6538 and will typically fail initialization with a `Logic Error` in SenseCraft AI.
- **CSI Ribbon Orientation:** Insert the ribbon cable with the **exposed metal contact pads facing DOWN toward the PCB contacts**. The cable must be seated completely straight and square before closing the black latch — even slight skew causes I2C sensor-ID read failures (`Logic Error` on boot).

### 3.2 XIAO 2×7 Header Pin Mapping

When the XIAO ESP32-C6 is seated in the Vision AI V2's XIAO header, the pins map as follows:

| XIAO Pin | XIAO ESP32-C6 GPIO | Vision AI V2 (HX6538) | Function / Bus |
| :--- | :--- | :--- | :--- |
| `5V` (`VUSB`) | 5V rail | `VMAIN` / `VUSB` | 5 V power rail |
| `GND` | GND | `GND` | Common ground |
| `3V3` | 3.3V rail | `VCC_3V3` | 3.3 V regulated rail |
| `D0` / `A0` | `GPIO0` | `PA0` | GPIO / ADC |
| `D1` / `A1` | `GPIO1` | `PB11` | GPIO / ADC |
| `D2` / `A2` | `GPIO2` | `PB8` | GPIO / ADC |
| `D3` | `GPIO21` | `RST` / GPIO | Reset / GPIO |
| **`D4` (SDA)** | **`GPIO22`** | **`PA3` (`I2C0_SDA`)** | **I2C Data** (default slave addr **`0x62`**) |
| **`D5` (SCL)** | **`GPIO23`** | **`PA2` (`I2C0_SCL`)** | **I2C Clock** (100–400 kHz) |
| **`D6` (TX)** | **`GPIO16`** | **`PB6` (`UART1_RX`)** | **Host UART TX** (SSCMA AT protocol, up to `921600` bps) |
| **`D7` (RX)** | **`GPIO17`** | **`PB7` (`UART1_TX`)** | **Host UART RX** (SSCMA AT protocol, up to `921600` bps) |
| `D8` (SCK) | `GPIO19` | `PB4` (`SSPIM_SCLK`) | SPI Clock |
| `D9` (MISO) | `GPIO20` | `PB3` (`SSPIM_DI`) | SPI MISO |
| `D10` (MOSI) | `GPIO18` | `PB2` (`SSPIM_D0`) | SPI MOSI |

*(Note: The HX6538 also has an internal SPI CS on `PB5` (`SSPIM_CS`). The side Grove connector is level-shifted and has a separate `GROVE_5V_IN` net on the [board schematic](https://files.seeedstudio.com/wiki/grove-vision-ai-v2/Grove_Vision_AI_Module_V2_Circuit_Diagram.pdf). Verify the power and logic levels before wiring an external host.)*

---

## 4. Host Communication (SSCMA AT Protocol)

The stock/SenseCraft firmware on the Grove Vision AI V2 runs **SSCMA-Micro** (*SenseCraft Model Assistant*), exposing a text/JSON-line **AT command protocol** over **UART** (`921600` bps) or **I2C** (address `0x62`, 100–400 kHz).

### 4.1 Choosing UART vs. I2C

| Criterion | I2C (`0x62`) | UART (`921600` bps) |
| :--- | :--- | :--- |
| **Bandwidth** | Low (100–400 kHz); best for compact detection results (boxes/classes/scores) | High; handles dense detections, logs, and base64/JPEG frame previews |
| **Wiring** | Shared bus (also exposed on Grove port) | Dedicated point-to-point TX/RX |
| **Recommendation** | Fine for polling classification/box metadata every few seconds | **Preferred** if pulling snapshots or streaming frequent multi-object detections |

### 4.2 Common SSCMA AT Commands

- `AT+RST` — Reset the Vision AI V2 and report boot readiness.
- `AT+INFO?` — Query device info, firmware version, and UUID.
- `AT+MODEL?` — Query currently loaded AI model metadata.
- `AT+STAT?` — Check inference engine status.
- `AT+INVOKE` / `AT+START` / `AT+STOP` — Trigger single-shot or continuous inference.

Responses return structured JSON payloads containing bounding boxes (`[x, y, w, h, score, target]`), classification scores, and optional base64-encoded preview images.

### 4.3 Host Libraries (XIAO ESP32-C6)

- **Arduino / PlatformIO:** Use [`Seeed_Arduino_SSCMA`](https://github.com/Seeed-Studio/Seeed_Arduino_SSCMA) (`SSCMA AI; AI.begin(); AI.invoke();` -> `AI.boxes`, `AI.classes`, `AI.points`).
- **ESP-IDF / Rust (`esp-hal` / `esp-idf-hal`):** Speak the SSCMA AT command protocol directly over UART (`GPIO16`/`GPIO17`) or I2C (`GPIO22`/`GPIO23`, addr `0x62`) per [`Seeed-Studio/SSCMA-Micro`](https://github.com/Seeed-Studio/SSCMA-Micro).

---

## 5. Firmware, Models & Flashing Workflows

### 5.1 Linux Serial Setup

When connected via USB-C, the Grove Vision AI V2 enumerates as a USB-to-UART device (typically `/dev/ttyACM0` or `/dev/ttyUSB0`). Ensure the user has serial permissions:

```bash
sudo usermod -aG dialout $USER
# (log out and back in, or apply temporary ACL:)
sudo setfacl -m u:$USER:rw /dev/ttyACM0
```

### 5.2 Deployment Options

#### Option A: SenseCraft AI (Fastest Bring-Up)
1. Open [SenseCraft AI](https://sensecraft.seeed.cc/) in a WebSerial-capable browser (Chrome/Edge).
2. Connect the Grove Vision AI V2 via USB-C and verify live camera preview + pre-trained model inference.
3. Deploy custom INT8 `.tflite` models (automatically compiled for Ethos-U55 via Vela) directly from the browser.

#### Option B: Edge Impulse (Custom Vision or Audio Models)
- Supported vision architectures: **FOMO**, **MobileNetV1/V2**, **EfficientNet-Lite**, **YOLOv5n / YOLOv8n** (INT8 quantized, Ethos-U55 accelerated).
- Supported audio pipelines: **MFCC / Spectrogram** -> 1D/2D CNN or anomaly detection from the onboard PDM mic.
- Export firmware or `.tflite` and flash over serial using the Xmodem script:

```bash
python3 xmodem/xmodem_send.py \
  --port=/dev/ttyACM0 \
  --baudrate=921600 \
  --protocol=xmodem \
  --file=firmware.img \
  --model="path/to/model_vela.tflite 0x200000 0x00000"
```

#### Option C: Himax WiseEye2 C/C++ SDK (Full Control, Dual Vision + Audio)
Use the official SDK ([`HimaxWiseEyePlus/Seeed_Grove_Vision_AI_Module_V2`](https://github.com/HimaxWiseEyePlus/Seeed_Grove_Vision_AI_Module_V2)) when you need custom firmware logic, MicroSD logging, or combined vision + PDM microphone inference:

- **Audio / PDM Examples in SDK:**
  - `pdm_record`: Captures raw audio from the onboard PDM microphone (optionally logging to MicroSD for building a 3D printer audio dataset).
  - `kws_pdm_record`: Runs on-device MFCC feature extraction + Keyword Transformer (`kwt`) inference on the Ethos-U55 NPU.
- **Build & Flash Flow:**
  1. Set `APP_TYPE` in the SDK Makefile (e.g., `APP_TYPE = kws_pdm_record` or a vision/SSCMA target).
  2. Compile with the GNU Arm Embedded Toolchain (`make`) and package `output.img` via `we2_image_gen_local`.
  3. Compile any custom INT8 `.tflite` model with Arm's **Vela** compiler (`ethos-u-vela`) targeting `ethos-u55-64` / the WiseEye2 config before flashing.
  4. Flash firmware and model offsets via `xmodem_send.py` (at `921600` bps).

---

## 6. 3D Printer Failure Detection Notes (for `starstar`)

### 6.1 Recommended Multi-Modal Detection Split

| Failure Mode | Primary Sensor | Suggested Model / Signal |
| :--- | :--- | :--- |
| **Spaghetti** | CSI Camera (OV5647) | Quantized YOLOv8n / YOLOv5n or MobileNet classifier (224×224–320×320, sampled every 3–5 s) |
| **Blob of death / hotend buildup** | CSI Camera (nozzle ROI) | Object detector (`blob` class) focused on the nozzle/heater block region |
| **Detached / warped print** | CSI Camera | Object detector or frame-diff / classifier against expected print region |
| **Nozzle clog (extruder skipping)** | Onboard PDM Mic | MFCC + tiny CNN / anomaly detector for periodic clicking/grinding (~1–5 Hz click train) |
| **Bed crash / belt skipping** | Onboard PDM Mic | Impulse / spectral anomaly detector for sharp mechanical thuds or stepper stall buzz |
| **Cooling fan failure** | Onboard PDM Mic | Narrowband FFT / spectrogram shift monitoring |

### 6.2 Practical Mounting & Reliability Tips

- **Lighting:** OV5647 performs poorly in dim enclosures; pair with a fixed, diffused LED light aimed at the nozzle/bed to prevent exposure drift and false positives.
- **Mounting:** Mount rigidly to the printer frame (not the moving Y-bed on a bed-slinger like the Prusa MK4/MINI) with a clear view of the nozzle-to-part interface.
- **False-Positive Guard:** Require $N$ consecutive positive detections (e.g., 3–5 frames over 10–20 seconds) before surfacing an alert for operator review. Measure false alerts on complete print sessions before fixing the persistence threshold.
- **Thermal Envelope:** Keep electronics outside heated chamber hot zones if printing ASA/PC in an enclosure.

---

## 7. Bring-Up Checklist (When Hardware Arrives)

1. **Inspect Camera Sensor:** Confirm the camera module is **OV5647** (not IMX219). Seat the CSI ribbon squarely with metal contacts facing down toward the PCB.
2. **USB-C Smoke Test:** Plug the Grove Vision AI V2 alone into USB-C, verify `/dev/ttyACM0` (or `/dev/ttyUSB0`), and confirm live camera output in SenseCraft AI.
3. **PDM Mic Check:** Verify microphone capture using the SDK's `pdm_record` or Edge Impulse data forwarder.
4. **Seat XIAO ESP32-C6:** Attach the XIAO ESP32-C6 to the 2×7 header and verify `AT+INFO?` / `AT+MODEL?` communication over I2C (`0x62`) or UART (`921600`).
5. **Wi-Fi Integration:** Flash a minimal Wi-Fi 6 client on the XIAO ESP32-C6 to post inference telemetry/alerts to `starstar`.

---

## 8. Upstream References

- [Seeed Studio Wiki — Grove Vision AI Module V2](https://wiki.seeedstudio.com/grove_vision_ai_v2/)
- [Seeed Studio Wiki — XIAO ESP32C6](https://wiki.seeedstudio.com/xiao_esp32c6_getting_started/)
- [SSCMA-Micro (Firmware & AT Protocol)](https://github.com/Seeed-Studio/SSCMA-Micro)
- [Seeed_Arduino_SSCMA (Host Library)](https://github.com/Seeed-Studio/Seeed_Arduino_SSCMA)
- [Himax WiseEye2 SDK for Grove Vision AI V2](https://github.com/HimaxWiseEyePlus/Seeed_Grove_Vision_AI_Module_V2)
- [Seeed OPL KiCad Library (Schematics)](https://github.com/Seeed-Studio/OPL_Kicad_Library)
- [SenseCraft AI Platform](https://sensecraft.seeed.cc/)
