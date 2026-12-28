// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2025-2026 Anthony Hofmeister

use super::super::UsbDeviceConfig;
use super::super::control::{
    Ep0InCompletion, SetupAction, complete_ep0_in, control, handle_setup_request,
};
#[cfg(components_keyboard)]
use super::super::keyboard::ENDPOINT as KEY_EP;
use super::super::midi::{SysexReceiver, parse_usb_midi_packet};
use super::super::queues::queues;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use stm32_metapac as pac;

#[path = "otg_fs_init.rs"]
mod initialization;
use initialization::Error as HardwareError;

const EP_MAX_PACKET: usize = 4 * super::super::queues::USB_EVENTS_PER_PACKET;

static READY: AtomicBool = AtomicBool::new(false);
static LAST_ERROR: AtomicU8 = AtomicU8::new(0);

fn fail_hardware(error: HardwareError) {
    let _ = LAST_ERROR.compare_exchange(0, error as u8, Ordering::Relaxed, Ordering::Relaxed);
    READY.store(false, Ordering::Release);
    cortex_m::peripheral::NVIC::mask(pac::Interrupt::OTG_FS);
    let otg = pac::USB_OTG_FS;
    otg.gintmsk().write(|w| w.0 = 0);
    otg.gahbcfg().modify(|w| w.set_gint(false));
    otg.dctl().modify(|w| w.set_sdis(true));
}

struct OtgFsState {
    sysex_rx: SysexReceiver,
    rx_paused: bool,
    pending_setup: Option<[u8; 8]>,
    ep0_status_in: bool,
}

impl OtgFsState {
    const fn new() -> Self {
        Self {
            sysex_rx: SysexReceiver::new(),
            rx_paused: false,
            pending_setup: None,
            ep0_status_in: false,
        }
    }
}

struct OtgFsStateCell(UnsafeCell<OtgFsState>);
unsafe impl Sync for OtgFsStateCell {}

static OTG_STATE: OtgFsStateCell = OtgFsStateCell(UnsafeCell::new(OtgFsState::new()));

pub fn init(cfg: &'static UsbDeviceConfig) {
    cortex_m::peripheral::NVIC::mask(pac::Interrupt::OTG_FS);
    READY.store(false, Ordering::Release);
    LAST_ERROR.store(0, Ordering::Relaxed);
    control().init(cfg);
    queues().clear();
    let state = unsafe { &mut *OTG_STATE.0.get() };
    state.sysex_rx.reset();
    state.rx_paused = false;
    state.pending_setup = None;
    state.ep0_status_in = false;

    if let Err(error) = initialization::initialize() {
        fail_hardware(error);
        return;
    }
    unsafe {
        let mut nvic = cortex_m::Peripherals::steal().NVIC;
        nvic.set_priority(pac::Interrupt::OTG_FS, 0x40);
        cortex_m::peripheral::NVIC::unpend(pac::Interrupt::OTG_FS);
    }
    READY.store(true, Ordering::Release);
    initialization::connect();
    unsafe {
        cortex_m::peripheral::NVIC::unmask(pac::Interrupt::OTG_FS);
    }
}

pub fn poll() {
    if !READY.load(Ordering::Acquire) {
        return;
    }
    if let Err(error) = poll_inner() {
        fail_hardware(error);
    }
}

fn poll_inner() -> Result<(), HardwareError> {
    let otg = pac::USB_OTG_FS;
    let mut budget = initialization::POLL_LIMIT;

    loop {
        let ints = pac::otg::regs::Gintsts(otg.gintsts().read().0 & otg.gintmsk().read().0);
        if ints.0 == 0 {
            break;
        }
        budget = budget
            .checked_sub(1)
            .ok_or(HardwareError::InterruptProgress)?;

        if ints.usbrst() {
            reset_core()?;
            otg.gintsts().write(|w| w.set_usbrst(true));
            continue;
        }

        if ints.enumdne() {
            otg.gintsts().write(|w| w.set_enumdne(true));
            otg.diepctl(0).modify(|w| w.set_mpsiz(0));
            otg.gusbcfg().modify(|w| w.set_trdt(6));
            otg.dctl().modify(|w| w.set_cginak(true));
            continue;
        }

        if ints.rxflvl() {
            service_rx_fifo()?;
        }

        if ints.iepint() {
            service_in_endpoints();
        }

        if ints.oepint() {
            service_out_endpoints()?;
        }

        if ints.usbsusp() {
            otg.gintsts().write(|w| w.set_usbsusp(true));
        }
        if ints.wkupint() {
            otg.gintsts().write(|w| w.set_wkupint(true));
        }

        let after_ints = otg.gintsts().read();
        if (after_ints.0 & (1 << 4 | 1 << 12 | 1 << 18 | 1 << 19)) == 0 {
            break;
        }
    }

    pump_tx();
    Ok(())
}

#[inline(never)]
#[cold]
fn reset_core() -> Result<(), HardwareError> {
    let otg = pac::USB_OTG_FS;
    let Some(cfg) = control().cfg else {
        return Ok(());
    };
    control().init(cfg);
    queues().clear();
    let state = unsafe { &mut *OTG_STATE.0.get() };
    state.sysex_rx.reset();
    state.rx_paused = false;
    state.pending_setup = None;
    state.ep0_status_in = false;

    otg.dctl().modify(|w| w.set_rwusig(false));
    initialization::flush_tx(0x10)?;
    for ep in 0..initialization::ENDPOINT_COUNT {
        otg.diepint(ep).write(|w| w.0 = 0xffff_ffff);
        otg.doepint(ep).write(|w| w.0 = 0xffff_ffff);
        otg.diepctl(ep).modify(|w| w.set_stall(false));
        otg.doepctl(ep).modify(|w| w.set_stall(false));
    }
    otg.daintmsk().write(|w| {
        w.set_iepm(1);
        w.set_oepm(1);
    });
    otg.doepmsk().write(|w| {
        w.set_stupm(true);
        w.set_xfrcm(true);
    });
    otg.diepmsk().write(|w| w.set_xfrcm(true));
    otg.dcfg().modify(|w| w.set_dad(0));
    arm_ep0_setup();
    Ok(())
}

#[inline(never)]
fn arm_ep0_setup() {
    let otg = pac::USB_OTG_FS;
    // SETUP reception reserves three 8-byte packets.
    otg.doeptsiz(0).write(|w| {
        w.set_xfrsiz(24);
        w.set_pktcnt(1);
        w.set_rxdpid_stupcnt(3);
    });
    otg.doepctl(0).modify(|w| {
        w.set_epena(true);
        w.set_usbaep(true);
    });
}

fn arm_ep0_status_out() {
    let otg = pac::USB_OTG_FS;
    // The status OUT transfer reserves one full packet despite its zero length.
    otg.doeptsiz(0).write(|w| {
        w.set_xfrsiz(EP_MAX_PACKET as u32);
        w.set_pktcnt(1);
        w.set_rxdpid_stupcnt(3);
    });
    otg.doepctl(0).modify(|w| {
        w.set_epena(true);
        w.set_cnak(true);
    });
}

fn service_rx_fifo() -> Result<(), HardwareError> {
    let otg = pac::USB_OTG_FS;
    let mut budget = initialization::POLL_LIMIT;

    while otg.gintsts().read().rxflvl() {
        budget = budget.checked_sub(1).ok_or(HardwareError::RxDrain)?;
        let status = otg.grxstsp().read();
        let ep_num = status.epnum() as usize;
        let bcnt = status.bcnt() as usize;
        let pktsts = status.pktstsd();

        match pktsts {
            pac::otg::vals::Pktstsd::SETUP_DATA_RX => {
                let w0 = otg.fifo(0).read().0;
                let w1 = otg.fifo(0).read().0;
                let mut setup = [0u8; 8];
                setup[0..4].copy_from_slice(&w0.to_ne_bytes());
                setup[4..8].copy_from_slice(&w1.to_le_bytes());

                control().abort_transfer();
                let state = unsafe { &mut *OTG_STATE.0.get() };
                state.pending_setup = Some(setup);
                state.ep0_status_in = false;
            }
            pac::otg::vals::Pktstsd::OUT_DATA_RX => {
                // Each USB MIDI event is exactly one FIFO word. Drain any
                // short final word without forwarding an incomplete event.
                let midi = ep_num == 1 && control().configuration != 0;
                let state = unsafe { &mut *OTG_STATE.0.get() };
                let q = queues();
                for i in 0..bcnt.div_ceil(4) {
                    let word = otg.fifo(0).read().0;
                    if midi && i < bcnt / 4 {
                        parse_usb_midi_packet(
                            &word.to_ne_bytes(),
                            &mut state.sysex_rx,
                            &mut |event| q.midi_rx.push(event),
                            &mut |port, data| q.sysex_rx.push_frame(port, data),
                        );
                    }
                }
            }
            pac::otg::vals::Pktstsd::OUT_DATA_DONE => {
                if ep_num == 1 {
                    resume_rx();
                }
            }
            pac::otg::vals::Pktstsd::SETUP_DATA_DONE => {}
            _ => {
                let words = (bcnt + 3) / 4;
                for _ in 0..words {
                    let _ = otg.fifo(0).read().0;
                }
            }
        }
    }
    Ok(())
}

// Only resume deliberately withheld transfers. Called after freeing
// MIDI or SysEx space, with the USB interrupt masked.
#[inline(never)]
pub(crate) fn resume_paused_rx() {
    if unsafe { (*OTG_STATE.0.get()).rx_paused } && READY.load(Ordering::Acquire) {
        resume_rx();
    }
}

#[inline(never)]
fn reserve_rx_packet() -> bool {
    let state = unsafe { &mut *OTG_STATE.0.get() };
    state.rx_paused = !queues().can_receive_packet(state.sysex_rx.pending_bytes());
    !state.rx_paused
}

#[inline(never)]
fn resume_rx() {
    let otg = pac::USB_OTG_FS;
    if control().configuration == 0 || otg.doepctl(1).read().epena() || !reserve_rx_packet() {
        return;
    }

    otg.doeptsiz(1).write(|w| {
        w.set_pktcnt(1);
        w.set_xfrsiz(EP_MAX_PACKET as u32);
    });
    otg.doepctl(1).modify(|w| {
        w.set_cnak(true);
        w.set_epena(true);
    });
}

fn service_in_endpoints() {
    let otg = pac::USB_OTG_FS;
    let daint = otg.daint().read();

    if daint.iepint() & 1 != 0 {
        let ep_ints = otg.diepint(0).read();
        otg.diepint(0).write_value(ep_ints);

        if ep_ints.xfrc() {
            let setup_pending = unsafe { &*OTG_STATE.0.get() }.pending_setup.is_some();
            match complete_ep0_in(control(), setup_pending) {
                Ep0InCompletion::Ignore => {}
                Ep0InCompletion::SetAddress(address) => {
                    otg.dcfg().modify(|w| w.set_dad(address));
                    arm_ep0_setup();
                }
                Ep0InCompletion::SendPacket { data, len } => write_ep0_in(data, len),
                Ep0InCompletion::ArmOut => {
                    if unsafe { &*OTG_STATE.0.get() }.ep0_status_in {
                        arm_ep0_setup();
                    } else {
                        arm_ep0_status_out();
                    }
                }
            }
        }
    }

    if daint.iepint() & 2 != 0 {
        let ep_ints = otg.diepint(1).read();
        otg.diepint(1).write_value(ep_ints);
        pump_tx();
    }
}

fn service_out_endpoints() -> Result<(), HardwareError> {
    let otg = pac::USB_OTG_FS;
    let daint = otg.daint().read();

    if daint.oepint() & 1 != 0 {
        let ep_ints = otg.doepint(0).read();
        otg.doepint(0).write_value(ep_ints);
        if ep_ints.stup() {
            let setup = unsafe { &mut *OTG_STATE.0.get() }.pending_setup.take();
            if let Some(setup) = setup {
                otg.diepint(0).write(|w| w.0 = 0xffff_ffff);
                process_setup(setup)?;
            }
        } else if ep_ints.xfrc() && unsafe { &*OTG_STATE.0.get() }.pending_setup.is_none() {
            arm_ep0_setup();
        }
    }
    if daint.oepint() & 2 != 0 {
        let ep_ints = otg.doepint(1).read();
        otg.doepint(1).write_value(ep_ints);
    }
    Ok(())
}

#[inline(never)]
#[cold]
fn process_setup(setup: [u8; 8]) -> Result<(), HardwareError> {
    let otg = pac::USB_OTG_FS;

    match handle_setup_request(setup) {
        SetupAction::SendPacket { data, len } => {
            unsafe { &mut *OTG_STATE.0.get() }.ep0_status_in = false;
            write_ep0_in(data, len);
        }
        SetupAction::StatusIn => {
            unsafe { &mut *OTG_STATE.0.get() }.ep0_status_in = true;
            if let Some(address) = control().pending_address.take() {
                otg.dcfg().modify(|w| w.set_dad(address));
            }
            write_ep0_in(core::ptr::null(), 0);
        }
        SetupAction::Stall => {
            otg.diepctl(0).modify(|w| w.set_stall(true));
            otg.doepctl(0).modify(|w| w.set_stall(true));
            arm_ep0_setup();
        }
        SetupAction::ConfigurationChanged(cfg) => {
            unsafe { &mut *OTG_STATE.0.get() }.ep0_status_in = true;
            #[cfg(components_keyboard)]
            {
                // A fresh SET_CONFIGURATION must not replay old keyboard input.
                cancel_keyboard_transfer()?;
                otg.diepctl(KEY_EP).write(|w| {
                    w.set_snak(true);
                    if cfg != 0 {
                        w.set_mpsiz(8);
                        w.set_eptyp(pac::otg::vals::Eptyp::INTERRUPT);
                        w.set_txfnum(KEY_EP as u8);
                        w.set_sd0pid_sevnfrm(true);
                        w.set_usbaep(true);
                    }
                });
            }
            if cfg != 0 {
                otg.diepctl(1).write(|w| {
                    w.set_mpsiz(64);
                    w.set_eptyp(pac::otg::vals::Eptyp::BULK);
                    w.set_txfnum(1);
                    w.set_sd0pid_sevnfrm(true);
                    w.set_snak(true);
                    w.set_usbaep(true);
                });

                otg.doeptsiz(1).write(|w| {
                    w.set_pktcnt(1);
                    w.set_xfrsiz(64);
                });
                let ready = reserve_rx_packet();
                otg.doepctl(1).write(|w| {
                    w.set_mpsiz(64);
                    w.set_eptyp(pac::otg::vals::Eptyp::BULK);
                    w.set_sd0pid_sevnfrm(true);
                    w.set_cnak(ready);
                    w.set_snak(!ready);
                    w.set_epena(ready);
                    w.set_usbaep(true);
                });

                otg.daintmsk().write(|w| {
                    w.set_iepm(3);
                    w.set_oepm(3);
                });
                pump_tx();
            } else {
                deconfigure_data_endpoints()?;
                otg.daintmsk().write(|w| {
                    w.set_iepm(1);
                    w.set_oepm(1);
                });
            }
            if unsafe { &*OTG_STATE.0.get() }.pending_setup.is_none() {
                write_ep0_in(core::ptr::null(), 0);
            }
        }
    }
    Ok(())
}

fn stop_in_endpoint(ep: usize) -> Result<(), HardwareError> {
    let otg = pac::USB_OTG_FS;
    if otg.diepctl(ep).read().epena() {
        otg.diepint(ep).write(|w| w.set_epdisd(true));
        otg.diepctl(ep).modify(|w| w.set_snak(true));
        otg.diepctl(ep).modify(|w| w.set_epdis(true));
        initialization::wait_until(HardwareError::InDisable, || !otg.diepctl(ep).read().epena())?;
    }
    Ok(())
}

fn deconfigure_data_endpoints() -> Result<(), HardwareError> {
    let otg = pac::USB_OTG_FS;
    stop_in_endpoint(1)?;
    if otg.doepctl(1).read().epena() {
        otg.dctl().modify(|w| w.set_sgonak(true));
        let mut budget = initialization::POLL_LIMIT;
        while !otg.gintsts().read().goutnakeff() {
            budget = budget.checked_sub(1).ok_or(HardwareError::OutNak)?;
            service_rx_fifo()?;
        }
        otg.doepint(1).write(|w| w.set_epdisd(true));
        if otg.doepctl(1).read().epena() {
            otg.doepctl(1).modify(|w| w.set_snak(true));
            otg.doepctl(1).modify(|w| w.set_epdis(true));
            initialization::wait_until(HardwareError::OutDisable, || {
                !otg.doepctl(1).read().epena()
            })?;
        }
        otg.dctl().modify(|w| w.set_cgonak(true));
    }
    otg.diepctl(1).write(|w| w.set_snak(true));
    otg.doepctl(1).write(|w| w.set_snak(true));
    initialization::flush_tx(1)?;
    service_rx_fifo()?;
    otg.diepint(1).write(|w| w.0 = 0xffff_ffff);
    otg.doepint(1).write(|w| w.0 = 0xffff_ffff);
    queues().clear();
    let state = unsafe { &mut *OTG_STATE.0.get() };
    state.sysex_rx.reset();
    state.rx_paused = false;
    Ok(())
}

#[inline(never)]
fn write_ep0_in(data: *const u8, len: usize) {
    let otg = pac::USB_OTG_FS;

    otg.dieptsiz(0).write(|w| {
        w.set_pktcnt(1);
        w.set_xfrsiz(len as _);
    });
    otg.diepctl(0).modify(|w| {
        w.set_cnak(true);
        w.set_epena(true);
    });

    if len > 0 && !data.is_null() {
        let slice = unsafe { core::slice::from_raw_parts(data, len) };
        let fifo = otg.fifo(0);
        let mut chunks = slice.chunks_exact(4);
        for chunk in &mut chunks {
            let val = u32::from_ne_bytes(chunk.try_into().unwrap());
            fifo.write_value(pac::otg::regs::Fifo(val));
        }
        let rem = chunks.remainder();
        if !rem.is_empty() {
            let mut tmp = [0u8; 4];
            tmp[..rem.len()].copy_from_slice(rem);
            let val = u32::from_ne_bytes(tmp);
            fifo.write_value(pac::otg::regs::Fifo(val));
        }
    }
}

#[cfg(components_keyboard)]
#[inline(never)]
fn cancel_keyboard_transfer() -> Result<(), HardwareError> {
    stop_in_endpoint(KEY_EP)?;
    initialization::flush_tx(KEY_EP as u8)?;
    pac::USB_OTG_FS.diepint(KEY_EP).write(|w| w.0 = 0xffff_ffff);
    Ok(())
}

#[cfg(components_keyboard)]
pub fn release_keyboard() {
    cortex_m::interrupt::free(|_| {
        let ctrl = control();
        // An unpolled press can still be in the dedicated TX FIFO. Cancel
        // it without resetting the endpoint's data toggle, then send all-up.
        if ctrl.configuration != 0
            && READY.load(Ordering::Acquire)
            && pac::USB_OTG_FS.diepctl(KEY_EP).read().epena()
        {
            if let Err(error) = cancel_keyboard_transfer() {
                fail_hardware(error);
            }
            ctrl.keyboard.send_release();
        } else {
            ctrl.keyboard.release_all();
        }
    });
}

// Poll EP2 on the 1 ms application tick. Only EP0 and MIDI need interrupt
// service. The host can leave EP2 unpolled without blocking MIDI or scanning.
#[cfg(components_keyboard)]
pub fn keyboard_tick() {
    cortex_m::interrupt::free(|_| {
        let ctrl = control();
        if ctrl.configuration == 0 || !READY.load(Ordering::Acquire) {
            return;
        }
        let otg = pac::USB_OTG_FS;
        let ready = !otg.diepctl(KEY_EP).read().epena();
        let Some(report) = ctrl.keyboard.tick(ready) else {
            return;
        };
        otg.diepint(KEY_EP).write(|w| w.set_xfrc(true));
        otg.dieptsiz(KEY_EP).write(|w| {
            w.set_pktcnt(1);
            w.set_xfrsiz(8);
        });
        otg.diepctl(KEY_EP).modify(|w| {
            w.set_cnak(true);
            w.set_epena(true);
        });
        for &bytes in report.as_chunks::<4>().0 {
            otg.fifo(KEY_EP)
                .write_value(pac::otg::regs::Fifo(u32::from_le_bytes(bytes)));
        }
    });
}

#[inline(never)]
pub fn pump_tx() {
    if !READY.load(Ordering::Acquire) {
        return;
    }
    let otg = pac::USB_OTG_FS;
    let ctrl = control();

    if ctrl.configuration == 0 {
        return;
    }

    let diepctl = otg.diepctl(1).read();
    if !diepctl.usbaep() || diepctl.epena() {
        return;
    }

    let q = queues();
    let count = q.midi_tx.len().min(EP_MAX_PACKET / 4);
    if count > 0 {
        otg.dieptsiz(1).write(|w| {
            w.set_pktcnt(1);
            w.set_xfrsiz((count * 4) as _);
        });
        otg.diepctl(1).modify(|w| {
            w.set_cnak(true);
            w.set_epena(true);
        });

        let fifo = otg.fifo(1);
        // The queue cannot change between measuring and draining it.
        for _ in 0..count {
            let packet = q.midi_tx.pop().unwrap();
            fifo.write_value(pac::otg::regs::Fifo(u32::from_ne_bytes(packet.data)));
        }
    }
}

#[unsafe(export_name = "OTG_FS")]
pub extern "C" fn otg_fs_handler() {
    poll();
}
