// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use crate::sys::driver::common::storage::ExtFlash;

mod buttons;
mod din;
mod input_filter;
pub mod led;
mod map;
mod runtime;
mod strike;
pub mod usb;
use crate::app::{AppHost, AppId};
use crate::sys::driver;
use crate::sys::settings;
use embassy_executor::Spawner;
use embassy_stm32::Config;
use embassy_stm32::gpio::{Level, Output, Speed};
use embassy_stm32::rcc::{
    AHBPrescaler, APBPrescaler, Hse, HseMode, Pll, PllMul, PllPDiv, PllPreDiv, PllQDiv, PllRDiv,
    PllSource, Sysclk,
};
use embassy_stm32::time::Hertz;
use static_cell::StaticCell;

use self::runtime::{RuntimeDriver, Scan};

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    unsafe {
        core::ptr::write_volatile(0xE000_E010 as *mut u32, 0);
        core::ptr::write_volatile(0xE000_ED04 as *mut u32, 1 << 25);

        let nvic = &*cortex_m::peripheral::NVIC::PTR;
        for i in 0..8 {
            nvic.icer[i].write(0xFFFF_FFFF);
            nvic.icpr[i].write(0xFFFF_FFFF);
        }
    }

    enable_cpu_caches();

    let mut config = Config::default();

    config.rcc.hse = Some(Hse {
        freq: Hertz(24_000_000),
        mode: HseMode::Oscillator,
    });
    config.rcc.pll_src = PllSource::HSE;
    config.rcc.pll = Some(Pll {
        prediv: PllPreDiv::from(24),
        mul: PllMul::MUL432,
        divp: Some(PllPDiv::DIV2),
        divq: Some(PllQDiv::DIV2),
        divr: None,
    });
    config.rcc.pllsai = Some(Pll {
        prediv: PllPreDiv::from(24),
        mul: PllMul::MUL192,
        divp: Some(PllPDiv::DIV4),
        divq: Some(PllQDiv::DIV2),
        divr: Some(PllRDiv::DIV2),
    });
    config.rcc.sys = Sysclk::PLL1_P;
    config.rcc.ahb_pre = AHBPrescaler::DIV1;
    config.rcc.apb1_pre = APBPrescaler::DIV4;
    config.rcc.apb2_pre = APBPrescaler::DIV2;
    config.rcc.mux.clk48sel = embassy_stm32::rcc::mux::Clk48sel::PLLSAI1_P;

    let p = embassy_stm32::init(config);

    unsafe {
        core::ptr::write_volatile(0xE000_ED08 as *mut u32, 0x0801_0000);
        cortex_m::interrupt::enable();
    }

    static RUNTIME_DRIVER: StaticCell<RuntimeDriver> = StaticCell::new();
    crate::storage::install(ExtFlash::new(p.SPI1, p.PA5, p.PB5, p.PB4, p.PA15));
    let runtime_driver = RUNTIME_DRIVER
        .init_with(|| RuntimeDriver::new(p.UART5, p.PD2, p.PC12, p.PA4, p.PA6, p.PA2, p.PA3));
    driver::install(runtime_driver);
    settings::load();

    let initial_m0_firmware = runtime_driver.detect_m0_firmware_before_stream(900);
    let m0_start = embassy_time::Instant::now();
    while !runtime_driver.is_ready() && m0_start.elapsed().as_millis() < 1500 {
        let _ = runtime_driver.poll(Scan::Regular);
        embassy_time::Timer::after_millis(1).await;
    }
    if runtime_driver.is_ready() && initial_m0_firmware.kind != runtime::M0_FW_ROADRUNNER {
        runtime_driver.confirm_legacy_m0_firmware();
    }

    // The 483 drives UART7 in both modes. PA7 selects what reaches
    // the second jack, low for OUT 2 and high for hardware THRU.
    let mut thru = Output::new(
        p.PA7,
        Level::from(settings::with(|s| s.midi.thru)),
        Speed::Low,
    );
    din::init(p.UART4, p.PC11, p.PA0, p.UART7, p.PE8);
    usb::init_event_queues();
    usb::init();

    static APP_HOST: StaticCell<AppHost> = StaticCell::new();
    let app_host = APP_HOST.init_with(|| AppHost::new(AppId::Boot));
    app_host.init();

    let mut last_m0_poll = embassy_time::Instant::now();
    let mut ticker = embassy_time::Ticker::every(embassy_time::Duration::from_millis(1));

    loop {
        ticker.next().await;

        app_host.service_usb(&mut ticker, |app_host| {
            while let Some(event) = driver::common::din::read() {
                app_host.route_midi_event(event);
            }
            while let Some(event) = usb::dequeue_midi_event() {
                app_host.route_midi_event(event);
            }

            runtime_driver.leds_task();

            app_host.route_tick_event();

            let m0_events = {
                let now = embassy_time::Instant::now();
                // While validating a project the surface only accepts
                // releases. Still sample it once per digital contact scan,
                // leaving time for a 49 KiB read before the next downbeat.
                // MIDI and player ticks above keep their normal cadence.
                let interval = if app_host.reading_project() { 4 } else { 1 };
                if now.duration_since(last_m0_poll).as_millis() >= interval {
                    last_m0_poll = now;
                    let mode = if app_host.sequencer_active() {
                        Scan::Sequencer
                    } else if app_host.current == AppId::Daw {
                        Scan::Live
                    } else {
                        Scan::Regular
                    };
                    runtime_driver.poll(mode)
                } else {
                    heapless::Vec::new()
                }
            };

            if !m0_events.is_empty() {
                for event in m0_events {
                    app_host.route_surface_event(event);
                }
                let route = settings::with(|s| s.midi.thru);
                if thru.is_set_high() != route {
                    thru.set_level(Level::from(route));
                }
            }
            runtime_driver.leds_task();
        });

        runtime_driver.leds_task();
    }
}

fn enable_cpu_caches() {
    unsafe {
        let mut peripherals = cortex_m::Peripherals::steal();
        peripherals.SCB.enable_icache();
        peripherals.SCB.enable_dcache(&mut peripherals.CPUID);
    }
}
