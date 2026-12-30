// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

pub mod din;
#[path = "../common/f103_flash.rs"]
pub(crate) mod flash;
pub mod grid;
pub mod inputs;
pub mod leds;
pub mod runtime;
pub mod usb;

use crate::app::{AftertouchEvent, AppHost, AppId, SurfaceEvent};
use crate::sys::driver;
use crate::sys::settings;
use embassy_executor::Spawner;
use embassy_futures::select::select;
use embassy_stm32::gpio::{Input, Level, Output, Pull, Speed};
use embassy_stm32::interrupt::InterruptExt;
use embassy_stm32::rcc::*;
use embassy_stm32::{Peri, peripherals};
use embassy_time::{Duration, Ticker};
use static_cell::{ConstStaticCell, StaticCell};
use stm32_metapac as pac;

const APP_VECTOR_TABLE: u32 = 0x0800_6400;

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
    config.rcc.hsi = true;
    config.rcc.hse = Some(Hse {
        freq: embassy_stm32::time::Hertz(6_000_000),
        mode: HseMode::Oscillator,
    });
    config.rcc.pll = Some(Pll {
        src: PllSource::HSE,
        prediv: PllPreDiv::DIV1,
        mul: PllMul::MUL12,
    });
    config.rcc.sys = Sysclk::PLL1_P;
    config.rcc.ahb_pre = AHBPrescaler::DIV1;
    config.rcc.apb1_pre = APBPrescaler::DIV2;
    config.rcc.apb2_pre = APBPrescaler::DIV1;

    let p = embassy_stm32::init(config);

    // embassy leaves its TIM4 time-driver interrupt at the reset-default
    // preemption priority (P0). Our BASEPRI critical section (see
    // `leds::ScanPriorityCriticalSection`) reserves P0 exclusively for the LED
    // scan and only masks P1..P15, so every embassy-managed interrupt must sit
    // at >= P1 to stay covered by critical sections. Bump TIM4 to P1 before any
    // timer alarm can fire concurrently with a critical section.
    embassy_stm32::interrupt::TIM4.set_priority(embassy_stm32::interrupt::Priority::P1);

    init_usb_board(p.PA10, p.PA11, p.PA12);

    usb::init_event_queues();
    usb::init();

    let grid = GRID.init_with(grid::Grid::new);
    din::init(p.USART3, p.PB11, p.PB10);
    let runtime_driver = RUNTIME_DRIVER.init_with(|| runtime::RuntimeDriver::new(grid));
    driver::install(runtime_driver);
    crate::storage::install(flash::Flash::new(p.FLASH));
    settings::load();

    // The main task owns the app host. Interrupts deliver events through queues.
    let app_host = APP_HOST.init_with(|| AppHost::new(AppId::Boot));
    app_host.init();
    leds::start_scan(grid as *mut grid::Grid);
    grid.start_adc_scan();

    let mut ticker = Ticker::every(Duration::from_millis(1));
    let mut tick_200hz_divider = 0u8;
    let sysex = SYSEX.take();

    loop {
        // Check the surface deadline first, even under sustained USB load.
        if select(ticker.next(), usb::hardware::pma::wait_rx())
            .await
            .is_second()
        {
            usb::drain_rx(app_host, sysex);
            continue;
        }

        grid.tick_1khz_collect();
        while let Some(event) = driver::common::din::read() {
            app_host.route_midi_event(event);
        }

        tick_200hz_divider = (tick_200hz_divider + 1) % 5;
        if tick_200hz_divider == 0 {
            grid.tick_200hz();
        }

        app_host.route_tick_event();

        while let Some(event) = grid.poll_event() {
            match event {
                inputs::GridEvent::Press { index, value } => {
                    app_host.route_surface_event(SurfaceEvent {
                        pressed: true,
                        index,
                        value,
                    });
                }
                inputs::GridEvent::Release { index } => {
                    app_host.route_surface_event(SurfaceEvent {
                        pressed: false,
                        index,
                        value: 0,
                    });
                }
                inputs::GridEvent::Aftertouch { index, value } => {
                    app_host.route_aftertouch_event(AftertouchEvent { index, value });
                }
            }
        }

        if app_host.flush_project(sysex) {
            // Single-bank flash stalled the task. Service queued input
            // before the next tick instead of replaying stale MIDI clocks.
            ticker.reset();
        }
        settings::flush_requested();

        grid.tick_1khz_start();
    }
}

fn init_usb_board(
    pa10: Peri<'static, peripherals::PA10>,
    pa11: Peri<'static, peripherals::PA11>,
    pa12: Peri<'static, peripherals::PA12>,
) {
    // The USB peripheral itself is still managed by the existing PMA driver,
    // but its board-level reset and pin setup use Embassy's GPIO HAL.
    let mut usb_reset = Output::new(pa10, Level::Low, Speed::Low);
    let usb_dm = Input::new(pa11, Pull::None);
    let usb_dp = Input::new(pa12, Pull::None);
    cortex_m::asm::delay(720_000);
    usb_reset.set_high();

    // Dropping Embassy GPIO drivers returns their pins to a floating state.
    // Keep ownership for the lifetime of the firmware instead.
    core::mem::forget((usb_reset, usb_dm, usb_dp));

    // The selected STM32F103RB package has no Embassy pin token for PD4,
    // though this board's legacy setup drives its GPIO register. Keep this
    // one package-specific exception typed at the PAC level rather than
    // inventing an unsafe peripheral token.
    pac::RCC.apb2enr().modify(|w| w.set_gpioden(true));
    pac::GPIOD.cr(0).modify(|w| {
        w.0 = (w.0 & !(0xf << 16)) | (0x2 << 16);
    });
    pac::GPIOD.bsrr().write_value(pac::gpio::regs::Bsrr(1 << 4));
}
