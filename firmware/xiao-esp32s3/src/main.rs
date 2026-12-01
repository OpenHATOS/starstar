//! Boot stub for the XIAO ESP32-S3 host board.

#![no_std]
#![no_main]

use core::panic::PanicInfo;

esp_bootloader_esp_idf::esp_app_desc!();

#[esp_hal::main]
fn main() -> ! {
    let _peripherals = esp_hal::init(esp_hal::Config::default());
    idle()
}

#[panic_handler]
fn panic(_info: &PanicInfo<'_>) -> ! {
    idle()
}

fn idle() -> ! {
    loop {
        core::hint::spin_loop();
    }
}
