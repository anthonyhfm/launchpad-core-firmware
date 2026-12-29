// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

mod hw;
mod runtime;
mod surface;
mod usb;

use crate::app::{AppHost, AppId, SurfaceEvent};
use crate::sys::driver;
use cortex_m_rt::entry;
use runtime::RuntimeDriver;
use stm32_metapac as _;
use surface::Surface;

#[entry]
fn main() -> ! {
    unsafe {
        core::ptr::write_volatile(0xE000_E010 as *mut u32, 0);
        core::ptr::write_volatile(0xE000_ED04 as *mut u32, 1 << 25);
        let nvic = &*cortex_m::peripheral::NVIC::PTR;
        for i in 0..2 {
            nvic.icer[i].write(0xffff_ffff);
            nvic.icpr[i].write(0xffff_ffff);
        }

        (*cortex_m::peripheral::SCB::PTR)
            .vtor
            .write(hw::APP_VECTOR_TABLE);
    }

    hw::init_clocks();
    init_board_gpios();
    usb::init();
    usb_enable_pullup();

    // Owned by main. The USB IRQ only queues raw events.
    static mut SYSEX: usb::midi::SysexReceiver = usb::midi::SysexReceiver::new();
    let sysex = unsafe { &mut *core::ptr::addr_of_mut!(SYSEX) };
    static mut SURFACE: Surface = Surface::new();
    static mut RUNTIME: RuntimeDriver = RuntimeDriver::new(core::ptr::null_mut());
    static mut APP_HOST: core::mem::MaybeUninit<AppHost> = core::mem::MaybeUninit::uninit();
    let host = unsafe { &mut *core::ptr::addr_of_mut!(APP_HOST) }.write(AppHost::new(AppId::Boot));

    // The app calls the driver synchronously. End each surface borrow
    // before dispatching events that might call back into the driver.
    let surface = core::ptr::addr_of_mut!(SURFACE);
    unsafe {
        (*surface).init();
        let runtime = &mut *core::ptr::addr_of_mut!(RUNTIME);
        runtime.set_surface(surface);
        driver::install(runtime);
        crate::sys::settings::load();
        host.init();
        (*surface).start_scan();
    }

    hw::init_tick_timer();

    unsafe {
        cortex_m::interrupt::enable();
    }

    loop {
        // Check and sleep atomically. A pending IRQ wakes WFI even when
        // PRIMASK defers its handler until we leave the critical section.
        let (ready, tick) = cortex_m::interrupt::free(|cs| {
            let ready = usb::queues::queues().rx_ready();
            let tick = hw::take_tick(cs);
            if !ready && !tick {
                cortex_m::asm::wfi();
            }
            (ready, tick)
        });
        if ready {
            // Process at most one transfer's worth of events per tick check.
            usb::drain_rx(host, sysex);
        }

        if tick {
            unsafe { (*surface).tick_1khz() };
            host.route_tick_event();

            while let Some(event) = unsafe { (*surface).poll_event() } {
                let event = match event {
                    surface::SurfaceEvent::Press { index, value } => SurfaceEvent {
                        pressed: true,
                        index,
                        value,
                    },
                    surface::SurfaceEvent::Release { index } => SurfaceEvent {
                        pressed: false,
                        index,
                        value: 0,
                    },
                };
                host.route_surface_event(event);
            }
        }
    }
}

fn init_board_gpios() {
    hw::init_gpio_clocks();
    hw::pac::GPIOA.odr().write_value(hw::pac::gpio::regs::Odr(0));
    hw::pac::GPIOA.cr(0).write_value(hw::pac::gpio::regs::Cr(0x1491_1111));
    hw::pac::GPIOA.cr(1).write_value(hw::pac::gpio::regs::Cr(0x4444_4111));
    hw::pac::GPIOB.odr().write_value(hw::pac::gpio::regs::Odr(7));
    hw::pac::GPIOB.cr(0).write_value(hw::pac::gpio::regs::Cr(0x1114_4111));
    hw::pac::GPIOB.cr(1).write_value(hw::pac::gpio::regs::Cr(0x9191_1111));
    hw::pac::GPIOC.cr(0).write_value(hw::pac::gpio::regs::Cr(0x1111_1111));
    hw::pac::GPIOC.cr(1).write_value(hw::pac::gpio::regs::Cr(0x1111_1111));
    hw::pac::GPIOD.cr(0).write_value(hw::pac::gpio::regs::Cr(0x1111_1111));
    hw::pac::GPIOD.cr(1).write_value(hw::pac::gpio::regs::Cr(0x1111_1111));
    usb_disable_pullup();
    cortex_m::asm::delay(hw::SYSCLK_HZ / 50);
}

fn usb_enable_pullup() {
    hw::pac::GPIOA.bsrr().write(|w| w.set_bs(10, true));
}

fn usb_disable_pullup() {
    hw::pac::GPIOA.bsrr().write(|w| w.set_br(10, true));
}
