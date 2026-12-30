// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

#[path = "../common/f103_flash.rs"]
pub(crate) mod flash;
pub mod grid;
pub mod inputs;
pub mod leds;
pub mod runtime;
mod startup;
pub mod usb;

use crate::app::{AppHost, AppId, SurfaceEvent};
use crate::sys::driver;
use crate::sys::settings;
use embassy_executor::Spawner;
use embassy_futures::select::select;
use embassy_stm32::interrupt::InterruptExt;
use embassy_stm32::rcc::*;
use embassy_time::{Duration, Instant, Timer};
use static_cell::{ConstStaticCell, StaticCell};

const APP_VECTOR_TABLE: u32 = 0x0800_3400;

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    static GRID: StaticCell<grid::Grid> = StaticCell::new();
    static RUNTIME_DRIVER: StaticCell<runtime::RuntimeDriver> = StaticCell::new();
    static APP_HOST: StaticCell<AppHost> = StaticCell::new();
    static SYSEX: ConstStaticCell<usb::midi::SysexReceiver> =
        ConstStaticCell::new(usb::midi::SysexReceiver::new());

    unsafe {
        (*cortex_m::peripheral::SCB::PTR)
            .vtor
            .write(APP_VECTOR_TABLE);
    }

    let mut config = embassy_stm32::Config::default();
    config.rcc.hse = Some(Hse {
        freq: embassy_stm32::time::Hertz(6_000_000),
        mode: HseMode::Oscillator,
    });
    config.rcc.pll = Some(Pll {
        src: PllSource::HSE,
        prediv: PllPreDiv::DIV1,
        mul: PllMul::MUL8,
    });
    config.rcc.sys = Sysclk::PLL1_P;
    config.rcc.ahb_pre = AHBPrescaler::DIV1;
    config.rcc.apb1_pre = APBPrescaler::DIV2;
    config.rcc.apb2_pre = APBPrescaler::DIV2;

    let p = embassy_stm32::init(config);

    embassy_stm32::interrupt::TIM4.set_priority(embassy_stm32::interrupt::Priority::P1);

    load_boot_settings();
    init_usb_board();

    usb::init_event_queues();
    usb::init();

    let grid = GRID.init(grid::Grid::new());
    let runtime_driver = RUNTIME_DRIVER.init(runtime::RuntimeDriver::new(grid));
    driver::install(runtime_driver);
    crate::storage::install(flash::Flash::new(p.FLASH));
    settings::load();

    let app_host = APP_HOST.init_with(|| AppHost::new(AppId::Boot));
    app_host.init();
    leds::start_scan(grid as *mut grid::Grid);

    let mut next_tick = Instant::now() + Duration::from_millis(1);
    let sysex = SYSEX.take();
    loop {
        // Check the deadline between USB batches. On the 48 MHz MK2,
        // skip registering both wakeups while the ring already has data.
        if Instant::now() < next_tick
            && (usb::hardware::pma::rx_ready()
                || select(Timer::at(next_tick), usb::hardware::pma::wait_rx())
                    .await
                    .is_second())
        {
            usb::drain_rx(app_host, sysex);
            continue;
        }
        next_tick += Duration::from_millis(1);

        // A busy RX ring can keep this task runnable. Decode the buttons
        // here so they never have to wait for the executor to go idle.
        grid.tick_1khz();
        app_host.route_tick_event();

        while let Some(event) = grid.poll_event() {
            match event {
                inputs::GridEvent::Press { index, value } => {
                    let Some(&index) = inputs::BUTTON_TO_SURFACE_INDEX.get(index as usize) else {
                        continue;
                    };

                    app_host.route_surface_event(SurfaceEvent {
                        pressed: true,
                        index,
                        value,
                    });
                }
                inputs::GridEvent::Release { index } => {
                    let Some(&index) = inputs::BUTTON_TO_SURFACE_INDEX.get(index as usize) else {
                        continue;
                    };

                    app_host.route_surface_event(SurfaceEvent {
                        pressed: false,
                        index,
                        value: 0,
                    });
                }
            }
        }

        if app_host.flush_project(sysex) {
            // Single-bank flash stalled the task. Service queued input
            // before the next tick instead of replaying stale MIDI clocks.
            next_tick = Instant::now() + Duration::from_millis(1);
        }
        settings::flush_requested();
    }
}

fn init_usb_board() {
    const RCC_APB2ENR: *mut u32 = 0x4002_1018 as *mut u32;
    const GPIOA_CRH: *mut u32 = 0x4001_0804 as *mut u32;
    const GPIOA_BSRR: *mut u32 = 0x4001_0810 as *mut u32;
    const GPIOA_BRR: *mut u32 = 0x4001_0814 as *mut u32;
    const IOPAEN: u32 = 1 << 2;
    const PA10_PA12_MODE_MASK: u32 = 0xfff << 8;
    const PA10_OUTPUT_PA11_PA12_FLOATING: u32 = (0x2 << 8) | (0x4 << 12) | (0x4 << 16);

    unsafe {
        core::ptr::write_volatile(RCC_APB2ENR, core::ptr::read_volatile(RCC_APB2ENR) | IOPAEN);
        core::ptr::write_volatile(
            GPIOA_CRH,
            (core::ptr::read_volatile(GPIOA_CRH) & !PA10_PA12_MODE_MASK)
                | PA10_OUTPUT_PA11_PA12_FLOATING,
        );
        core::ptr::write_volatile(GPIOA_BRR, 1 << 10);
        cortex_m::asm::delay(720_000);
        core::ptr::write_volatile(GPIOA_BSRR, 1 << 10);
    }
}

// Bootloader's append-only settings page (MK2 171, 0x080036e8).
static USER_CHANNELS: core::sync::atomic::AtomicU16 = core::sync::atomic::AtomicU16::new(0x0d05);
pub fn user_channels() -> [u8; 2] {
    USER_CHANNELS
        .load(core::sync::atomic::Ordering::Relaxed)
        .to_le_bytes()
}
static DEVICE_ID: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
pub fn device_id() -> u8 {
    DEVICE_ID.load(core::sync::atomic::Ordering::Relaxed)
}
fn load_boot_settings() {
    // Read only. An erased page selects User 1 channel 6 and User 2 channel 14.
    let page = unsafe { core::slice::from_raw_parts(0x0800_fc00 as *const u32, 256) };
    if let Some(record) = page.iter().take_while(|&&r| r != u32::MAX).last() {
        let [id, a, b, _] = record.to_le_bytes();
        if id < 16 {
            DEVICE_ID.store(id, core::sync::atomic::Ordering::Relaxed);
        }
        let channels = [
            if (5..=7).contains(&a) { a } else { 5 },
            if (13..=15).contains(&b) { b } else { 13 },
        ];
        USER_CHANNELS.store(
            u16::from_le_bytes(channels),
            core::sync::atomic::Ordering::Relaxed,
        );
    }
}

// MK2 171, 0x08003ccc. Set the boot request in BKP_DR1 and disconnect
// the USB pull-up on PA10 before issuing SYSRESETREQ.
pub fn enter_bootloader() -> ! {
    unsafe {
        let apb1 = 0x4002_101c as *mut u32;
        let pwr = 0x4000_7000 as *mut u32;
        let dr1 = 0x4000_6c04 as *mut u32;
        apb1.write_volatile(apb1.read_volatile() | (3 << 27));
        pwr.write_volatile(pwr.read_volatile() | (1 << 8));
        dr1.write_volatile(dr1.read_volatile() | 1);
        (0x4001_0810 as *mut u32).write_volatile(1 << 26);
    }
    cortex_m::asm::delay(4_800_000);
    cortex_m::peripheral::SCB::sys_reset()
}

pub fn boot_revision() -> u32 {
    // Version field read by MK2 171 at 0x0800568c.
    unsafe { (0x0800_0130 as *const u32).read_volatile() }
}
