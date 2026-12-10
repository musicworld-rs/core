pub mod arm;
pub mod thumb;

use crate::mem::Bus;

pub const MODE_USR: u32 = 0x10;
pub const MODE_FIQ: u32 = 0x11;
pub const MODE_IRQ: u32 = 0x12;
pub const MODE_SVC: u32 = 0x13;
pub const MODE_ABT: u32 = 0x17;
pub const MODE_UND: u32 = 0x1B;
pub const MODE_SYS: u32 = 0x1F;

pub const FLAG_N: u32 = 1 << 31;
pub const FLAG_Z: u32 = 1 << 30;
pub const FLAG_C: u32 = 1 << 29;
pub const FLAG_V: u32 = 1 << 28;
pub const FLAG_Q: u32 = 1 << 27;
pub const FLAG_I: u32 = 1 << 7;
pub const FLAG_F: u32 = 1 << 6;
pub const FLAG_T: u32 = 1 << 5;

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepOutcome {
    Ok,
    Halted(&'static str),
}

#[derive(Clone)]
pub struct Cpu {
    /// Active R0..R15 (R15 holds the address of the currently executing instruction).
    pub r: [u32; 16],
    pub cpsr: u32,
    pub spsr: u32,

    // Banked registers
    pub usr_r8_12: [u32; 5],
    pub usr_r13_14: [u32; 2],
    pub fiq_r8_12: [u32; 5],
    pub fiq_r13_14: [u32; 2],
    pub fiq_spsr: u32,
    pub irq_r13_14: [u32; 2],
    pub irq_spsr: u32,
    pub svc_r13_14: [u32; 2],
    pub svc_spsr: u32,
    pub abt_r13_14: [u32; 2],
    pub abt_spsr: u32,
    pub und_r13_14: [u32; 2],
    pub und_spsr: u32,

    pub cp15: Cp15,
    pub faulted_hard: bool,
    pub cycles: u64,
    pub branched: bool,
    pub faulted: bool,
    pub data_aborts: u64,
    pub prefetch_aborts: u64,
    pub undef_count: u64,
    pub swi_count: u64,
    pub irq_count: u64,
    pub fatal_error_hit: bool,
}

impl Cpu {
    pub fn new(entry_pc: u32) -> Self {
        let mut cpu = Self {
            r: [0; 16],
            cpsr: MODE_SVC | FLAG_I | FLAG_F,
            spsr: 0,
            usr_r8_12: [0; 5],
            usr_r13_14: [0; 2],
            fiq_r8_12: [0; 5],
            fiq_r13_14: [0; 2],
            fiq_spsr: 0,
            irq_r13_14: [0; 2],
            irq_spsr: 0,
            svc_r13_14: [0; 2],
            svc_spsr: 0,
            abt_r13_14: [0; 2],
            abt_spsr: 0,
            und_r13_14: [0; 2],
            und_spsr: 0,
            cp15: Cp15,
            faulted_hard: false,
            cycles: 0,
            branched: false,
            faulted: false,
            data_aborts: 0,
            prefetch_aborts: 0,
            undef_count: 0,
            swi_count: 0,
            irq_count: 0,
            fatal_error_hit: false,
        };
        cpu.r[15] = entry_pc;
        cpu
    }

    #[inline]
    pub fn is_thumb(&self) -> bool {
        (self.cpsr & FLAG_T) != 0
    }

    #[inline]
    pub fn mode(&self) -> u32 {
        self.cpsr & 0x1F
    }

    #[inline]
    pub fn is_priv(&self) -> bool {
        self.mode() != MODE_USR
    }

    #[inline]
    pub fn pc(&self) -> u32 {
        self.r[15]
    }

    #[inline]
    pub fn flag_n(&self) -> bool {
        (self.cpsr & FLAG_N) != 0
    }
    #[inline]
    pub fn flag_z(&self) -> bool {
        (self.cpsr & FLAG_Z) != 0
    }
    #[inline]
    pub fn flag_c(&self) -> bool {
        (self.cpsr & FLAG_C) != 0
    }
    #[inline]
    pub fn flag_v(&self) -> bool {
        (self.cpsr & FLAG_V) != 0
    }

    #[inline]
    pub fn set_nz(&mut self, val: u32) {
        self.cpsr &= !(FLAG_N | FLAG_Z);
        if (val as i32) < 0 {
            self.cpsr |= FLAG_N;
        }
        if val == 0 {
            self.cpsr |= FLAG_Z;
        }
    }

    #[inline]
    pub fn set_c(&mut self, c: bool) {
        if c {
            self.cpsr |= FLAG_C;
        } else {
            self.cpsr &= !FLAG_C;
        }
    }

    #[inline]
    pub fn set_v(&mut self, v: bool) {
        if v {
            self.cpsr |= FLAG_V;
        } else {
            self.cpsr &= !FLAG_V;
        }
    }

    #[inline]
    pub fn cond_passed(&self, cond: u32) -> bool {
        match cond & 0xF {
            0x0 => self.flag_z(),                                      // EQ
            0x1 => !self.flag_z(),                                     // NE
            0x2 => self.flag_c(),                                      // CS/HS
            0x3 => !self.flag_c(),                                     // CC/LO
            0x4 => self.flag_n(),                                      // MI
            0x5 => !self.flag_n(),                                     // PL
            0x6 => self.flag_v(),                                      // VS
            0x7 => !self.flag_v(),                                     // VC
            0x8 => self.flag_c() && !self.flag_z(),                    // HI
            0x9 => !self.flag_c() || self.flag_z(),                    // LS
            0xA => self.flag_n() == self.flag_v(),                     // GE
            0xB => self.flag_n() != self.flag_v(),                     // LT
            0xC => !self.flag_z() && (self.flag_n() == self.flag_v()), // GT
            0xD => self.flag_z() || (self.flag_n() != self.flag_v()),  // LE
            0xE => true,                                               // AL
            0xF => true, // NV / ARMv5 unconditional space
            _ => unreachable!(),
        }
    }

    pub fn switch_mode(&mut self, new_mode: u32) {
        let old_mode = self.cpsr & 0x1F;
        let new_mode = new_mode & 0x1F;
        if old_mode == new_mode {
            return;
        }

        // Save current banked registers
        if old_mode == MODE_FIQ {
            self.fiq_r8_12.copy_from_slice(&self.r[8..13]);
        } else if new_mode == MODE_FIQ {
            self.usr_r8_12.copy_from_slice(&self.r[8..13]);
        }
        match old_mode {
            MODE_USR | MODE_SYS => {
                self.usr_r13_14[0] = self.r[13];
                self.usr_r13_14[1] = self.r[14];
            }
            MODE_FIQ => {
                self.fiq_r13_14[0] = self.r[13];
                self.fiq_r13_14[1] = self.r[14];
                self.fiq_spsr = self.spsr;
            }
            MODE_IRQ => {
                self.irq_r13_14[0] = self.r[13];
                self.irq_r13_14[1] = self.r[14];
                self.irq_spsr = self.spsr;
            }
            MODE_SVC => {
                self.svc_r13_14[0] = self.r[13];
                self.svc_r13_14[1] = self.r[14];
                self.svc_spsr = self.spsr;
            }
            MODE_ABT => {
                self.abt_r13_14[0] = self.r[13];
                self.abt_r13_14[1] = self.r[14];
                self.abt_spsr = self.spsr;
            }
            MODE_UND => {
                self.und_r13_14[0] = self.r[13];
                self.und_r13_14[1] = self.r[14];
                self.und_spsr = self.spsr;
            }
            _ => {}
        }

        // Load new banked registers
        if new_mode == MODE_FIQ {
            self.r[8..13].copy_from_slice(&self.fiq_r8_12);
        } else if old_mode == MODE_FIQ {
            self.r[8..13].copy_from_slice(&self.usr_r8_12);
        }
        match new_mode {
            MODE_USR | MODE_SYS => {
                self.r[13] = self.usr_r13_14[0];
                self.r[14] = self.usr_r13_14[1];
                self.spsr = 0;
            }
            MODE_FIQ => {
                self.r[13] = self.fiq_r13_14[0];
                self.r[14] = self.fiq_r13_14[1];
                self.spsr = self.fiq_spsr;
            }
            MODE_IRQ => {
                self.r[13] = self.irq_r13_14[0];
                self.r[14] = self.irq_r13_14[1];
                self.spsr = self.irq_spsr;
            }
            MODE_SVC => {
                self.r[13] = self.svc_r13_14[0];
                self.r[14] = self.svc_r13_14[1];
                self.spsr = self.svc_spsr;
            }
            MODE_ABT => {
                self.r[13] = self.abt_r13_14[0];
                self.r[14] = self.abt_r13_14[1];
                self.spsr = self.abt_spsr;
            }
            MODE_UND => {
                self.r[13] = self.und_r13_14[0];
                self.r[14] = self.und_r13_14[1];
                self.spsr = self.und_spsr;
            }
            _ => {}
        }

        self.cpsr = (self.cpsr & !0x1F) | new_mode;
    }

    pub fn set_cpsr(&mut self, val: u32) {
        let new_mode = val & 0x1F;
        self.switch_mode(new_mode);
        self.cpsr = val;
    }

    pub fn set_pc(&mut self, addr: u32) {
        self.r[15] = if self.is_thumb() {
            addr & !1
        } else {
            addr & !3
        };
        self.branched = true;
    }

    /// Branch with ARMv5T Thumb interworking (bit 0 sets T flag).
    pub fn set_pc_interwork(&mut self, addr: u32) {
        if (addr & 1) != 0 {
            self.cpsr |= FLAG_T;
            self.r[15] = addr & !1;
        } else {
            self.cpsr &= !FLAG_T;
            self.r[15] = addr & !3;
        }
        self.branched = true;
    }

    pub fn take_exception(&mut self, mode: u32, vector_off: u32, lr_val: u32, mask_fiq: bool) {
        let old_cpsr = self.cpsr;
        self.switch_mode(mode);
        self.spsr = old_cpsr;
        self.r[14] = lr_val;
        self.cpsr = (self.cpsr & !FLAG_T) | FLAG_I | if mask_fiq { FLAG_F } else { 0 };
        self.r[15] = 0xFFFF_0000u32.wrapping_add(vector_off);
        self.branched = true;
    }

    /// Standalone: no MMU and no OS, so any access outside the flat memory is a hard stop.
    fn fault(&mut self, what: &str, va: u32) {
        if !self.faulted_hard {
            eprintln!("[CPU] {what} at pc=0x{:08X} va=0x{va:08X}", self.r[15]);
            self.dump_regs();
        }
        self.faulted_hard = true;
        self.faulted = true;
    }

    // --- Flat memory access ---

    #[inline(always)]
    pub fn fetch32(&mut self, bus: &mut Bus, va: u32) -> Option<u32> {
        let r = bus.read32(va & !3);
        if r.is_none() {
            self.fault("prefetch abort", va);
        }
        r
    }

    #[inline(always)]
    pub fn fetch16(&mut self, bus: &mut Bus, va: u32) -> Option<u16> {
        let r = bus.read16(va & !1);
        if r.is_none() {
            self.fault("prefetch abort", va);
        }
        r
    }

    /// Unaligned word reads rotate, as on the ARM926.
    #[inline(always)]
    pub fn mem_read32(&mut self, bus: &mut Bus, va: u32) -> Option<u32> {
        let r = bus.read32(va & !3).map(|w| w.rotate_right((va & 3) * 8));
        if r.is_none() {
            self.fault("data abort (read32)", va);
        }
        r
    }

    #[inline(always)]
    pub fn mem_read32_aligned(&mut self, bus: &mut Bus, va: u32) -> Option<u32> {
        let r = bus.read32(va & !3);
        if r.is_none() {
            self.fault("data abort (read32)", va);
        }
        r
    }

    #[inline(always)]
    pub fn mem_write32(&mut self, bus: &mut Bus, va: u32, val: u32) -> bool {
        let ok = bus.write32(va & !3, val);
        if !ok {
            self.fault("data abort (write32)", va);
        }
        ok
    }

    #[inline(always)]
    pub fn mem_read16(&mut self, bus: &mut Bus, va: u32) -> Option<u16> {
        let r = bus.read16(va & !1);
        if r.is_none() {
            self.fault("data abort (read16)", va);
        }
        r
    }

    #[inline(always)]
    pub fn mem_write16(&mut self, bus: &mut Bus, va: u32, val: u16) -> bool {
        let ok = bus.write16(va & !1, val);
        if !ok {
            self.fault("data abort (write16)", va);
        }
        ok
    }

    #[inline(always)]
    pub fn mem_read8(&mut self, bus: &mut Bus, va: u32) -> Option<u8> {
        let r = bus.read8(va);
        if r.is_none() {
            self.fault("data abort (read8)", va);
        }
        r
    }

    #[inline(always)]
    pub fn mem_write8(&mut self, bus: &mut Bus, va: u32, val: u8) -> bool {
        let ok = bus.write8(va, val);
        if !ok {
            self.fault("data abort (write8)", va);
        }
        ok
    }

    /// Read a register with ARM/Thumb PC+8 / PC+4 offset when reg == 15.
    #[inline]
    pub fn reg_arm(&self, idx: usize) -> u32 {
        if idx == 15 {
            self.r[15].wrapping_add(8)
        } else {
            self.r[idx]
        }
    }

    #[inline]
    pub fn reg_thumb(&self, idx: usize) -> u32 {
        if idx == 15 {
            self.r[15].wrapping_add(4)
        } else {
            self.r[idx]
        }
    }

    /// Execute one ARM or Thumb instruction.
    #[inline]
    pub fn step(&mut self, bus: &mut Bus) -> StepOutcome {
        self.branched = false;
        self.faulted = false;
        self.cycles += 1;
        let cur_pc = self.r[15];
        if self.is_thumb() {
            let Some(insn) = self.fetch16(bus, cur_pc) else {
                return StepOutcome::Halted("fault");
            };
            thumb::exec_thumb(self, bus, insn);
            if !self.branched && !self.faulted {
                self.r[15] = cur_pc.wrapping_add(2);
            }
        } else {
            let Some(insn) = self.fetch32(bus, cur_pc) else {
                return StepOutcome::Halted("fault");
            };
            arm::exec_arm(self, bus, insn);
            if !self.branched && !self.faulted {
                self.r[15] = cur_pc.wrapping_add(4);
            }
        }
        if self.faulted_hard {
            StepOutcome::Halted("fault")
        } else {
            StepOutcome::Ok
        }
    }

    pub fn dump_regs(&self) {
        println!(
            "  R0={:08X} R1={:08X} R2={:08X} R3={:08X} R4={:08X} R5={:08X} R6={:08X} R7={:08X}",
            self.r[0], self.r[1], self.r[2], self.r[3], self.r[4], self.r[5], self.r[6], self.r[7]
        );
        println!(
            "  R8={:08X} R9={:08X} R10={:08X} R11={:08X} R12={:08X} SP={:08X} LR={:08X} PC={:08X}",
            self.r[8],
            self.r[9],
            self.r[10],
            self.r[11],
            self.r[12],
            self.r[13],
            self.r[14],
            self.r[15]
        );
        println!(
            "  CPSR={:08X} ({} mode=0x{:02X} I={} F={} N={} Z={} C={} V={}) SPSR={:08X} cycles={}",
            self.cpsr,
            if self.is_thumb() { "Thumb" } else { "ARM" },
            self.mode(),
            (self.cpsr >> 7) & 1,
            (self.cpsr >> 6) & 1,
            self.flag_n() as u8,
            self.flag_z() as u8,
            self.flag_c() as u8,
            self.flag_v() as u8,
            self.spsr,
            self.cycles
        );
    }
}

#[inline]
pub fn add_with_carry(a: u32, b: u32, carry_in: bool) -> (u32, bool, bool) {
    let c = if carry_in { 1u64 } else { 0u64 };
    let u_sum = (a as u64) + (b as u64) + c;
    let res = u_sum as u32;
    let carry = u_sum > 0xFFFF_FFFF;
    let s_sum = (a as i32 as i64) + (b as i32 as i64) + (c as i64);
    let overflow = s_sum < (i32::MIN as i64) || s_sum > (i32::MAX as i64);
    (res, carry, overflow)
}

#[inline]
pub fn sat_add32(a: i32, b: i32) -> (i32, bool) {
    let s = (a as i64) + (b as i64);
    if s > i32::MAX as i64 {
        (i32::MAX, true)
    } else if s < i32::MIN as i64 {
        (i32::MIN, true)
    } else {
        (s as i32, false)
    }
}

#[inline]
pub fn sat_sub32(a: i32, b: i32) -> (i32, bool) {
    let s = (a as i64) - (b as i64);
    if s > i32::MAX as i64 {
        (i32::MAX, true)
    } else if s < i32::MIN as i64 {
        (i32::MIN, true)
    } else {
        (s as i32, false)
    }
}

/// Coprocessor stub: the synth never touches CP15 (no MMU/cache control in a standalone run).
#[derive(Default, Clone)]
pub struct Cp15;
impl Cp15 {
    pub fn mrc(&mut self, _crn: u8, _crm: u8, _op1: u8, _op2: u8) -> u32 {
        0
    }
    pub fn mcr(&mut self, _crn: u8, _crm: u8, _op1: u8, _op2: u8, _val: u32) {}
}
