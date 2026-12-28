// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

pub mod buttons;
pub mod grid;
pub mod led_scan;
pub mod leds;
pub mod runtime;
pub mod usb;

use crate::sys::driver::common::storage::ExtFlash;

use crate::app::{AppHost, AppId, SurfaceEvent};
use crate::sys::driver;
use crate::sys::settings;
use embassy_executor::Spawner;
use embassy_stm32::rcc::*;
use embassy_stm32::time::Hertz;
use embassy_time::{Duration, Ticker};
use static_cell::StaticCell;
use stm32_metapac as pac;

fn board_clock() -> (Hertz, PllPreDiv) {
    let enr = pac::RCC.ahb1enr();
    let was_enabled = enr.read().gpioben();
    enr.modify(|w| w.set_gpioben(true));
    let _ = enr.read();

    // Clear the two-bit mode and pull fields for PB5, PB6 and PB7.
    const STRAPS: u32 = 0x3f << 10;
    pac::GPIOB.moder().modify(|w| w.0 &= !STRAPS);
    pac::GPIOB.pupdr().modify(|w| w.0 &= !STRAPS);
    let board_id = (pac::GPIOB.idr().read().0 >> 5) & 0b111;
    enr.modify(|w| w.set_gpioben(was_enabled));

    if board_id == 0 {
        (Hertz(6_000_000), PllPreDiv::DIV3)
    } else {
        (Hertz(24_000_000), PllPreDiv::DIV12)
    }
}

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    static GRID: StaticCell<grid::Grid<'static>> = StaticCell::new();
    static RUNTIME_DRIVER: StaticCell<runtime::RuntimeDriver> = StaticCell::new();
    static APP_HOST: StaticCell<AppHost> = StaticCell::new();

    let mut config = embassy_stm32::Config::default();

    let (freq, prediv) = board_clock();
    config.rcc.hse = Some(Hse {
        freq,
        mode: HseMode::Oscillator,
    });

    config.rcc.pll_src = PllSource::HSE;

    config.rcc.pll = Some(Pll {
        prediv,
        mul: PllMul::MUL168,
        divp: Some(PllPDiv::DIV4),
        divq: Some(PllQDiv::DIV7),
        divr: None,
    });

    config.rcc.ahb_pre = AHBPrescaler::DIV1;
    config.rcc.apb1_pre = APBPrescaler::DIV2;
    config.rcc.apb2_pre = APBPrescaler::DIV1;
    config.rcc.sys = Sysclk::PLL1_P;
    config.rcc.mux.clk48sel = mux::Clk48sel::PLL1_Q;

    let p = embassy_stm32::init(config);

    usb::init_event_queues();
    usb::init();

    let grid = GRID.init_with(|| {
        grid::Grid::new(
            p.SPI2, p.PB13, p.PB15, p.PB14, p.PA1, p.PA4, p.PA8, p.PB0, p.PB1, p.PB2, p.PB8,
            p.PB10, p.PB12,
        )
    });

    crate::storage::install(ExtFlash::new(p.SPI1, p.PA5, p.PA7, p.PA6, p.PA2));
    let runtime_driver = RUNTIME_DRIVER.init_with(|| runtime::RuntimeDriver::new(grid));
    driver::install(runtime_driver);
    settings::load();

    let app_host = APP_HOST.init_with(|| AppHost::new(AppId::Boot));
    let mut prev_pressed = [false; 100];
    app_host.init();

    led_scan::start(grid as *mut grid::Grid<'static>);

    let mut ticker = Ticker::every(Duration::from_millis(1));

    loop {
        ticker.next().await;

        app_host.service_usb(&mut ticker, |app_host| {
            while let Some(event) = usb::dequeue_midi_event() {
                app_host.route_midi_event(event);
            }

            app_host.route_tick_event();

            if led_scan::take_frame_complete() {
                for index in 0..100 {
                    if !grid.button_is_valid(index) {
                        continue;
                    }

                    let pressed = grid.button_is_pressed(index);
                    let was_pressed = &mut prev_pressed[index as usize];

                    if pressed != *was_pressed {
                        *was_pressed = pressed;

                        app_host.route_surface_event(SurfaceEvent {
                            pressed: pressed,
                            index: (index % 10) + (9 - (index / 10)) * 10,
                            value: if pressed { 127 } else { 0 },
                        });
                    }
                }
            }

            // Submit input changes before a potentially slow storage operation.
            usb::hardware::otg_fs::keyboard_tick();
        });
    }
}
