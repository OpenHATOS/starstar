# Printer enclosure sensor hardware

## Boards and roles

| Hardware | Role | Constraints to verify |
| --- | --- | --- |
| Grove Vision AI Module V2 | Camera and inference coprocessor. Seeed specifies a Himax WiseEye2 HX6538 with two Cortex-M55 cores, an Ethos-U55 NPU, a 15-pin CSI connector, onboard digital PDM microphone, microSD slot and USB-to-UART bridge. | Record the board revision, selected camera driver and installed firmware image. Test the microphone and camera together only after proving them separately. [Seeed board guide](https://wiki.seeedstudio.com/grove_vision_ai_v2/) · [Himax datasheet](https://files.seeedstudio.com/wiki/grove-vision-ai-v2/HX6538_datasheet.pdf) |
| XIAO ESP32-S3 | Compact Wi-Fi host for the deployed sensor. Seeed lists 2.4 GHz Wi-Fi, 8 MB flash and 8 MB PSRAM for the base S3. The Sense expansion has its own microphone. | Confirm the exact XIAO variant and antenna placement. Measure capture, buffering and upload under realistic enclosure signal strength. [XIAO ESP32-S3 guide](https://wiki.seeedstudio.com/xiao_esp32s3_getting_started/) |
| Raspberry Pi running Linux | Bench recorder for Grove USB serial, a separate microphone and printer telemetry. It can also host the CSI camera directly, using the correct ribbon for the Pi or Compute Module carrier. | Confirm the Pi or carrier model and available ports. If “Raspberry Pi module” means only a camera, use any Linux computer as the USB bench host. [Raspberry Pi camera documentation](https://www.raspberrypi.com/documentation/computers/camera_software.html) |

Identify the actual camera sensor before connecting it. Seeed's stock setup
documents OV5647 (Raspberry Pi Camera Module v1 and Seeed's OV5647 variants).
Seeed's SDK shows IMX219 and IMX477 selection in certain custom scenarios.
Treat those as separate firmware bring-ups. A ribbon that fits leaves sensor
and driver compatibility to verify. Attach the camera with power off and use
the connector photos to check the ribbon contact orientation. If using one
camera for both paths, move its ribbon between the Grove and the Pi while
unpowered. [Seeed camera FAQ](https://wiki.seeedstudio.com/grove_vision_ai_v2/#troubleshooting) · [Seeed WE2 SDK camera examples](https://github.com/Seeed-Studio/sscma-example-we2#how-to-add-support-for-raspberry-pi-camera)

## Grove-to-XIAO header

The following mapping uses the actual ESP32-S3 numbers and the Grove V2
schematic. Align the header labels and use a common ground. Begin with Grove
USB power on the bench with the XIAO disconnected. For a stacked assembly,
review the 5 V and 3.3 V connections and verify the power path before attaching
two USB supplies. The side Grove connector is shown on a separate level-shifted
I²C path with a `GROVE_5V_IN` net. For a Pi GPIO experiment use the verified
3.3 V header path or a suitable level shifter. Prefer USB for initial Pi bring-up.
[Seeed Grove V2 schematic](https://files.seeedstudio.com/wiki/grove-vision-ai-v2/Grove_Vision_AI_Module_V2_Circuit_Diagram.pdf) · [XIAO pinout](https://wiki.seeedstudio.com/xiao_esp32s3_getting_started/#hardware-overview)

| XIAO pin | ESP32-S3 GPIO | Grove header signal |
| --- | --- | --- |
| D6 TX | GPIO43 | HX6538 PB6 / UART1 RX, 3.3 V |
| D7 RX | GPIO44 | HX6538 PB7 / UART1 TX, 3.3 V |
| D4 SDA | GPIO5 | HX6538 PA3 / SDA, 3.3 V |
| D5 SCL | GPIO6 | HX6538 PA2 / SCL, 3.3 V |
| GND | GND | GND |

Reserve the header UART for SSCMA when implementing the bridge. Keep board
diagnostics on a separate interface such as the XIAO's USB Serial/JTAG.

## Image and audio paths

1. **USB serial for the bench.** With a supported camera, first verify a
   preview in SenseCraft. Then use Seeed's Python SSCMA client to confirm the
   exact firmware version and retrieve a JPEG over USB from the Pi or another
   Linux host. Close the browser session before opening the serial port.
   [SenseCraft setup](https://wiki.seeedstudio.com/grove_vision_ai_v2/) · [Seeed Python SSCMA client](https://github.com/Seeed-Studio/python-sscma)
2. **Header UART for the compact device.** Seeed documents 921600 baud and an
   image-enabled invocation that returns a base64 JPEG alongside inference
   data. Its IP camera demo uses an S3 Sense and version-specific firmware
   and Arduino UART setup. An older FAQ describes a results-only XIAO path.
   Verify the exact image, model, output size, simultaneous results and
   frames, and stable FPS with the actual boards. Use I²C at address `0x62`
   for initial control or compact results if useful. [Seeed AT guide](https://wiki.seeedstudio.com/grove_vision_ai_v2_at/) · [SSCMA protocol](https://github.com/Seeed-Studio/SSCMA-Micro/blob/main/docs/protocol/at-protocol-en_US.md) · [Seeed IP camera demo](https://wiki.seeedstudio.com/grove_vision_ai_v2_webcamera/)
3. **Calculate the link budget before selecting a frame rate.** At 921600
   baud with 8N1, UART can carry at most 92,160 encoded bytes/s. Base64 reduces
   the theoretical JPEG payload to about 69 kB/s. A 25 kB JPEG therefore
   caps ideal throughput around 2.8 fps before JSON, inference, buffering
   and network overhead. Mono 16 kHz PCM16 adds 32 kB/s before encapsulation.
   Measure JPEG size distribution in enclosure lighting and measure audio and
   image throughput separately before sharing a link.
4. **Record audio independently first.** Start with an existing USB
   microphone or recorder next to the intended mount, so the camera can
   stay on SSCMA. Seeed's Himax C/C++ SDK example demonstrates a separate
   PDM recording build, WAV extraction over serial and microSD access.
   Test its recording duration and verify microphone response before
   considering combined firmware. On an S3 Sense, its expansion microphone
   is another option. The base board would need an external microphone.
   [Himax microphone and SD example](https://wiki.seeedstudio.com/grove_vision_ai_v2_himax_sdk/) · [XIAO Sense microphone guide](https://wiki.seeedstudio.com/xiao_esp32s3_sense_mic/)
5. **Deploy models after measuring.** Train on a host and carry forward a
   quantized model with supported operators and measured arena size for
   the Grove. Seeed's workflows use TensorFlow Lite Micro with an
   Ethos-U55-compatible Vela build where applicable. PyTorch can be a
   training tool when the model has a verified export path to the selected
   runtime. [Seeed model deployment guide](https://wiki.seeedstudio.com/grove_vision_ai_v2_sscma/) · [Seeed WE2 SDK](https://github.com/Seeed-Studio/sscma-example-we2)

## Enclosure bench checks

- Position a fixed camera to see the nozzle and the full bed travel. Take
  screenshots at movement extremes and try diffuse fixed lighting. Record
  any nozzle or print regions consistently occluded by the toolhead.
- Keep hardware, ribbon and cable strain relief clear of hot surfaces and
  the full travel of the bed and toolhead. Measure temperature at the mount
  on a representative enclosed job and compare it with the limits of the
  populated parts. Put electronics outside the heated volume if needed.
- Try two repeatable microphone placements, one close to the extruder path
  and one on a fixed enclosure bracket. Note distance, enclosure door state,
  fans, gain and acoustic coupling. Use a fixed mount for the initial dataset.
