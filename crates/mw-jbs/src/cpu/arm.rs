use crate::cpu::{
    add_with_carry, sat_add32, sat_sub32, Cpu, FLAG_Q, FLAG_T, MODE_SVC, MODE_UND, MODE_USR,
};
use crate::mem::Bus;

pub fn exec_arm(cpu: &mut Cpu, bus: &mut Bus, insn: u32) {
    let cond = insn >> 28;

    // ARMv5 unconditional instruction space (cond == 0xF)
    if cond == 0xF {
        // BLX (immediate): 1111 101 H offset24
        if (insn & 0xFE00_0000) == 0xFA00_0000 {
            let h = (insn >> 24) & 1;
            let imm24 = ((insn & 0x00FF_FFFF) as i32) << 8 >> 6; // sign-extended * 4
            let target = cpu
                .reg_arm(15)
                .wrapping_add(imm24 as u32)
                .wrapping_add(h << 1);
            cpu.r[14] = cpu.r[15].wrapping_add(4);
            cpu.cpsr |= FLAG_T;
            cpu.r[15] = target & !1;
            cpu.branched = true;
            return;
        }
        // PLD (preload data): 1111 01 x 1 x 101 ... -> architectural no-op
        if (insn & 0xFD70_F000) == 0xF550_F000 {
            return;
        }
        // Other cond=0xF (CDP2/LDC2/STC2/MCR2/MRC2) -> ignore/undef
        return;
    }

    if !cpu.cond_passed(cond) {
        return;
    }

    let op_bits = (insn >> 25) & 0x7;

    match op_bits {
        0b000 | 0b001 => {
            if op_bits == 0b000 {
                // Check Multiply / Swap / Extra Load-Store / Misc (bits [7:4])
                let b7 = (insn >> 7) & 1;
                let b4 = (insn >> 4) & 1;
                if b7 == 1 && b4 == 1 {
                    let sh = (insn >> 5) & 0x3;
                    if sh == 0 {
                        // Multiply or Swap
                        if (insn & 0x0FB0_0FF0) == 0x0100_0090 {
                            exec_swp(cpu, bus, insn);
                            return;
                        }
                        if (insn & 0x0FC0_00F0) == 0x0000_0090 {
                            exec_mul(cpu, insn);
                            return;
                        }
                        if (insn & 0x0F80_00F0) == 0x0080_0090 {
                            exec_mull(cpu, insn);
                            return;
                        }
                    } else {
                        // Extra load/store: LDRH/STRH/LDRSB/LDRSH/LDRD/STRD
                        exec_extra_ldst(cpu, bus, insn);
                        return;
                    }
                }
                // Miscellaneous instructions (bits [27:23]=00010, bit 20=0)
                if (insn & 0x0F90_0000) == 0x0100_0000 {
                    let b7_4 = (insn >> 4) & 0xF;
                    if (b7_4 & 0x9) == 0x8 {
                        // Signed halfword multiply (SMLAxy, SMLAWy, SMULWy, SMLALxy, SMULxy)
                        exec_dsp_mul(cpu, insn);
                        return;
                    }
                    if b7_4 == 0x0 {
                        // MRS / MSR (register)
                        exec_mrs_msr(cpu, insn);
                        return;
                    }
                    if b7_4 == 0x1 {
                        let op = (insn >> 21) & 0x3;
                        if op == 1 {
                            // BX Rm
                            let rm = (insn & 0xF) as usize;
                            let target = cpu.reg_arm(rm);
                            cpu.set_pc_interwork(target);
                            return;
                        } else if op == 3 {
                            // CLZ Rd, Rm
                            let rd = ((insn >> 12) & 0xF) as usize;
                            let rm = (insn & 0xF) as usize;
                            cpu.r[rd] = cpu.reg_arm(rm).leading_zeros();
                            return;
                        }
                    }
                    if b7_4 == 0x3 && ((insn >> 21) & 0x3) == 1 {
                        // BLX Rm
                        let rm = (insn & 0xF) as usize;
                        let target = cpu.reg_arm(rm);
                        cpu.r[14] = cpu.r[15].wrapping_add(4);
                        cpu.set_pc_interwork(target);
                        return;
                    }
                    if b7_4 == 0x5 {
                        // QADD / QSUB / QDADD / QDSUB
                        exec_qadd_qsub(cpu, insn);
                        return;
                    }
                    if b7_4 == 0x7 && ((insn >> 21) & 0x3) == 1 {
                        // BKPT -> treat as no-op / log
                        println!("[CPU] ARM BKPT at 0x{:08X}", cpu.r[15]);
                        return;
                    }
                }
            } else {
                // op_bits == 0b001: check MSR (immediate)
                if (insn & 0x0FB0_0000) == 0x0320_0000 {
                    exec_msr_imm(cpu, insn);
                    return;
                }
            }
            exec_data_proc(cpu, insn);
        }
        0b010 | 0b011 => {
            if op_bits == 0b011 && ((insn >> 4) & 1) == 1 {
                // Architecturally undefined
                cpu.undef_count += 1;
                let pc = cpu.r[15];
                if cpu.undef_count <= 10 {
                    println!("[CPU] UNDEF ARM insn 0x{:08X} at 0x{:08X}", insn, pc);
                }
                cpu.take_exception(MODE_UND, 0x04, pc.wrapping_add(4), false);
                return;
            }
            exec_ldst(cpu, bus, insn);
        }
        0b100 => exec_ldm_stm(cpu, bus, insn),
        0b101 => exec_branch(cpu, insn),
        0b110 => {
            // Coprocessor LDC / STC (not used on CP15; ignore gracefully)
        }
        0b111 => {
            if ((insn >> 24) & 1) != 0 {
                // SWI
                cpu.swi_count += 1;
                let pc = cpu.r[15];
                let imm = insn & 0x00FF_FFFF;
                if cpu.swi_count <= 20 {
                    println!("[CPU] ARM SWI #0x{:X} at 0x{:08X}", imm, pc);
                }
                cpu.take_exception(MODE_SVC, 0x08, pc.wrapping_add(4), false);
            } else if ((insn >> 4) & 1) != 0 {
                // MCR / MRC
                exec_mcr_mrc(cpu, insn);
            }
            // CDP ignored
        }
        _ => unreachable!(),
    }
}

fn decode_shifter_operand(cpu: &Cpu, insn: u32) -> (u32, bool) {
    let old_c = cpu.flag_c();
    if ((insn >> 25) & 1) != 0 {
        // Immediate rotated right by rot*2
        let imm = insn & 0xFF;
        let rot = ((insn >> 8) & 0xF) * 2;
        if rot == 0 {
            (imm, old_c)
        } else {
            let val = imm.rotate_right(rot);
            (val, (val >> 31) != 0)
        }
    } else {
        let rm = (insn & 0xF) as usize;
        let shift_type = (insn >> 5) & 0x3;
        if ((insn >> 4) & 1) == 0 {
            // Immediate shift
            let val = cpu.reg_arm(rm);
            let amt = (insn >> 7) & 0x1F;
            match shift_type {
                0 => {
                    // LSL
                    if amt == 0 {
                        (val, old_c)
                    } else {
                        (val << amt, ((val >> (32 - amt)) & 1) != 0)
                    }
                }
                1 => {
                    // LSR
                    if amt == 0 {
                        (0, (val >> 31) != 0)
                    } else {
                        (val >> amt, ((val >> (amt - 1)) & 1) != 0)
                    }
                }
                2 => {
                    // ASR
                    if amt == 0 {
                        let sign = (val >> 31) != 0;
                        (if sign { 0xFFFF_FFFF } else { 0 }, sign)
                    } else {
                        (((val as i32) >> amt) as u32, ((val >> (amt - 1)) & 1) != 0)
                    }
                }
                3 => {
                    // ROR / RRX
                    if amt == 0 {
                        let c_bit = if old_c { 1u32 << 31 } else { 0 };
                        ((val >> 1) | c_bit, (val & 1) != 0)
                    } else {
                        let res = val.rotate_right(amt);
                        (res, (res >> 31) != 0)
                    }
                }
                _ => unreachable!(),
            }
        } else {
            // Register shift (R15 reads as PC+12 in register-shifted operands)
            let val = if rm == 15 {
                cpu.r[15].wrapping_add(12)
            } else {
                cpu.r[rm]
            };
            let rs = ((insn >> 8) & 0xF) as usize;
            let amt = cpu.r[rs] & 0xFF;
            if amt == 0 {
                return (val, old_c);
            }
            match shift_type {
                0 => {
                    // LSL
                    if amt < 32 {
                        (val << amt, ((val >> (32 - amt)) & 1) != 0)
                    } else if amt == 32 {
                        (0, (val & 1) != 0)
                    } else {
                        (0, false)
                    }
                }
                1 => {
                    // LSR
                    if amt < 32 {
                        (val >> amt, ((val >> (amt - 1)) & 1) != 0)
                    } else if amt == 32 {
                        (0, (val >> 31) != 0)
                    } else {
                        (0, false)
                    }
                }
                2 => {
                    // ASR
                    if amt < 32 {
                        (((val as i32) >> amt) as u32, ((val >> (amt - 1)) & 1) != 0)
                    } else {
                        let sign = (val >> 31) != 0;
                        (if sign { 0xFFFF_FFFF } else { 0 }, sign)
                    }
                }
                3 => {
                    // ROR
                    let m = amt & 31;
                    if m == 0 {
                        (val, (val >> 31) != 0)
                    } else {
                        let res = val.rotate_right(m);
                        (res, (res >> 31) != 0)
                    }
                }
                _ => unreachable!(),
            }
        }
    }
}

fn exec_data_proc(cpu: &mut Cpu, insn: u32) {
    let opcode = (insn >> 21) & 0xF;
    let s = ((insn >> 20) & 1) != 0;
    let rn_idx = ((insn >> 16) & 0xF) as usize;
    let rd_idx = ((insn >> 12) & 0xF) as usize;
    let reg_shift = ((insn >> 25) & 1) == 0 && ((insn >> 4) & 1) != 0;
    let rn = if rn_idx == 15 {
        cpu.r[15].wrapping_add(if reg_shift { 12 } else { 8 })
    } else {
        cpu.r[rn_idx]
    };

    let (op2, shifter_c) = decode_shifter_operand(cpu, insn);

    let mut write_rd = true;
    let res: u32;
    let mut c_out = shifter_c;
    let mut v_out = cpu.flag_v();
    let mut is_arith = false;

    match opcode {
        0x0 => res = rn & op2, // AND
        0x1 => res = rn ^ op2, // EOR
        0x2 => {
            // SUB
            is_arith = true;
            let (r, c, v) = add_with_carry(rn, !op2, true);
            res = r;
            c_out = c;
            v_out = v;
        }
        0x3 => {
            // RSB
            is_arith = true;
            let (r, c, v) = add_with_carry(op2, !rn, true);
            res = r;
            c_out = c;
            v_out = v;
        }
        0x4 => {
            // ADD
            is_arith = true;
            let (r, c, v) = add_with_carry(rn, op2, false);
            res = r;
            c_out = c;
            v_out = v;
        }
        0x5 => {
            // ADC
            is_arith = true;
            let (r, c, v) = add_with_carry(rn, op2, cpu.flag_c());
            res = r;
            c_out = c;
            v_out = v;
        }
        0x6 => {
            // SBC
            is_arith = true;
            let (r, c, v) = add_with_carry(rn, !op2, cpu.flag_c());
            res = r;
            c_out = c;
            v_out = v;
        }
        0x7 => {
            // RSC
            is_arith = true;
            let (r, c, v) = add_with_carry(op2, !rn, cpu.flag_c());
            res = r;
            c_out = c;
            v_out = v;
        }
        0x8 => {
            // TST
            write_rd = false;
            res = rn & op2;
        }
        0x9 => {
            // TEQ
            write_rd = false;
            res = rn ^ op2;
        }
        0xA => {
            // CMP
            write_rd = false;
            is_arith = true;
            let (r, c, v) = add_with_carry(rn, !op2, true);
            res = r;
            c_out = c;
            v_out = v;
        }
        0xB => {
            // CMN
            write_rd = false;
            is_arith = true;
            let (r, c, v) = add_with_carry(rn, op2, false);
            res = r;
            c_out = c;
            v_out = v;
        }
        0xC => res = rn | op2,  // ORR
        0xD => res = op2,       // MOV
        0xE => res = rn & !op2, // BIC
        0xF => res = !op2,      // MVN
        _ => unreachable!(),
    }

    if write_rd && rd_idx == 15 {
        if s {
            let spsr = cpu.spsr;
            cpu.set_cpsr(spsr);
        }
        cpu.set_pc(res);
        return;
    }

    if write_rd {
        cpu.r[rd_idx] = res;
    }

    if s {
        cpu.set_nz(res);
        cpu.set_c(c_out);
        if is_arith {
            cpu.set_v(v_out);
        }
    }
}

fn exec_mul(cpu: &mut Cpu, insn: u32) {
    let acc = ((insn >> 21) & 1) != 0;
    let s = ((insn >> 20) & 1) != 0;
    let rd = ((insn >> 16) & 0xF) as usize;
    let rn = ((insn >> 12) & 0xF) as usize;
    let rs = ((insn >> 8) & 0xF) as usize;
    let rm = (insn & 0xF) as usize;

    let mut res = cpu.r[rm].wrapping_mul(cpu.r[rs]);
    if acc {
        res = res.wrapping_add(cpu.r[rn]);
    }
    cpu.r[rd] = res;
    if s {
        cpu.set_nz(res);
    }
}

fn exec_mull(cpu: &mut Cpu, insn: u32) {
    let signed = ((insn >> 22) & 1) != 0;
    let acc = ((insn >> 21) & 1) != 0;
    let s = ((insn >> 20) & 1) != 0;
    let rd_hi = ((insn >> 16) & 0xF) as usize;
    let rd_lo = ((insn >> 12) & 0xF) as usize;
    let rs = ((insn >> 8) & 0xF) as usize;
    let rm = (insn & 0xF) as usize;

    let mut res: u64 = if signed {
        ((cpu.r[rm] as i32 as i64).wrapping_mul(cpu.r[rs] as i32 as i64)) as u64
    } else {
        (cpu.r[rm] as u64).wrapping_mul(cpu.r[rs] as u64)
    };
    if acc {
        let existing = ((cpu.r[rd_hi] as u64) << 32) | (cpu.r[rd_lo] as u64);
        res = res.wrapping_add(existing);
    }
    cpu.r[rd_lo] = res as u32;
    cpu.r[rd_hi] = (res >> 32) as u32;
    if s {
        cpu.cpsr &= !(crate::cpu::FLAG_N | crate::cpu::FLAG_Z);
        if (res >> 63) != 0 {
            cpu.cpsr |= crate::cpu::FLAG_N;
        }
        if res == 0 {
            cpu.cpsr |= crate::cpu::FLAG_Z;
        }
    }
}

fn exec_dsp_mul(cpu: &mut Cpu, insn: u32) {
    let op = (insn >> 21) & 0x3;
    let rd = ((insn >> 16) & 0xF) as usize;
    let rn = ((insn >> 12) & 0xF) as usize;
    let rs = ((insn >> 8) & 0xF) as usize;
    let rm = (insn & 0xF) as usize;
    let x = ((insn >> 5) & 1) != 0;
    let y = ((insn >> 6) & 1) != 0;

    let op_m = if x {
        (cpu.r[rm] >> 16) as i16 as i32
    } else {
        cpu.r[rm] as i16 as i32
    };
    let op_s = if y {
        (cpu.r[rs] >> 16) as i16 as i32
    } else {
        cpu.r[rs] as i16 as i32
    };

    match op {
        0 => {
            // SMLAxy
            let prod = op_m.wrapping_mul(op_s);
            let acc = cpu.r[rn] as i32;
            let sum = (prod as i64) + (acc as i64);
            cpu.r[rd] = sum as i32 as u32;
            if sum < i32::MIN as i64 || sum > i32::MAX as i64 {
                cpu.cpsr |= FLAG_Q;
            }
        }
        1 => {
            // SMLAWy (x==0) or SMULWy (x==1)
            let prod = (((cpu.r[rm] as i32 as i64) * (op_s as i64)) >> 16) as i32;
            if !x {
                let acc = cpu.r[rn] as i32;
                let sum = (prod as i64) + (acc as i64);
                cpu.r[rd] = sum as i32 as u32;
                if sum < i32::MIN as i64 || sum > i32::MAX as i64 {
                    cpu.cpsr |= FLAG_Q;
                }
            } else {
                cpu.r[rd] = prod as u32;
            }
        }
        2 => {
            // SMLALxy
            let prod = (op_m as i64) * (op_s as i64);
            let existing = (((cpu.r[rd] as u64) << 32) | (cpu.r[rn] as u64)) as i64;
            let res = existing.wrapping_add(prod) as u64;
            cpu.r[rn] = res as u32;
            cpu.r[rd] = (res >> 32) as u32;
        }
        3 => {
            // SMULxy
            cpu.r[rd] = op_m.wrapping_mul(op_s) as u32;
        }
        _ => unreachable!(),
    }
}

fn exec_qadd_qsub(cpu: &mut Cpu, insn: u32) {
    let op = (insn >> 21) & 0x3;
    let rn = ((insn >> 16) & 0xF) as usize;
    let rd = ((insn >> 12) & 0xF) as usize;
    let rm = (insn & 0xF) as usize;
    let a = cpu.r[rm] as i32;
    let b = cpu.r[rn] as i32;
    let (res, sat) = match op {
        0 => sat_add32(a, b),
        1 => sat_sub32(a, b),
        2 => {
            let (db, s1) = sat_add32(b, b);
            let (r, s2) = sat_add32(a, db);
            (r, s1 || s2)
        }
        3 => {
            let (db, s1) = sat_add32(b, b);
            let (r, s2) = sat_sub32(a, db);
            (r, s1 || s2)
        }
        _ => unreachable!(),
    };
    cpu.r[rd] = res as u32;
    if sat {
        cpu.cpsr |= FLAG_Q;
    }
}

fn exec_swp(cpu: &mut Cpu, bus: &mut Bus, insn: u32) {
    let byte = ((insn >> 22) & 1) != 0;
    let rn = ((insn >> 16) & 0xF) as usize;
    let rd = ((insn >> 12) & 0xF) as usize;
    let rm = (insn & 0xF) as usize;
    let addr = cpu.r[rn];
    if byte {
        if let Some(old) = cpu.mem_read8(bus, addr) {
            if cpu.mem_write8(bus, addr, cpu.r[rm] as u8) {
                cpu.r[rd] = old as u32;
            }
        }
    } else if let Some(old) = cpu.mem_read32(bus, addr) {
        if cpu.mem_write32(bus, addr, cpu.r[rm]) {
            cpu.r[rd] = old;
        }
    }
}

fn exec_mrs_msr(cpu: &mut Cpu, insn: u32) {
    let r_bit = ((insn >> 22) & 1) != 0;
    if ((insn >> 21) & 1) == 0 {
        // MRS Rd, CPSR/SPSR
        let rd = ((insn >> 12) & 0xF) as usize;
        cpu.r[rd] = if r_bit { cpu.spsr } else { cpu.cpsr };
    } else {
        // MSR CPSR/SPSR_fsxc, Rm
        let rm = (insn & 0xF) as usize;
        let val = cpu.r[rm];
        apply_msr(cpu, insn, r_bit, val);
    }
}

fn exec_msr_imm(cpu: &mut Cpu, insn: u32) {
    let r_bit = ((insn >> 22) & 1) != 0;
    let imm = insn & 0xFF;
    let rot = ((insn >> 8) & 0xF) * 2;
    let val = imm.rotate_right(rot);
    apply_msr(cpu, insn, r_bit, val);
}

fn apply_msr(cpu: &mut Cpu, insn: u32, r_bit: bool, val: u32) {
    let field_mask = (insn >> 16) & 0xF;
    let mut mask = 0u32;
    if (field_mask & 1) != 0 {
        mask |= 0x0000_00FF;
    }
    if (field_mask & 2) != 0 {
        mask |= 0x0000_FF00;
    }
    if (field_mask & 4) != 0 {
        mask |= 0x00FF_0000;
    }
    if (field_mask & 8) != 0 {
        mask |= 0xFF00_0000;
    }
    if !cpu.is_priv() {
        mask &= 0xF800_0000; // Unprivileged can only write flags
    }
    if r_bit {
        cpu.spsr = (cpu.spsr & !mask) | (val & mask);
    } else {
        // Never allow MSR to change T bit directly
        let m = mask & !FLAG_T;
        let new_cpsr = (cpu.cpsr & !m) | (val & m);
        cpu.set_cpsr(new_cpsr);
    }
}

fn exec_ldst(cpu: &mut Cpu, bus: &mut Bus, insn: u32) {
    let i_bit = ((insn >> 25) & 1) != 0; // 0 = immediate, 1 = shifted register
    let p = ((insn >> 24) & 1) != 0;
    let u = ((insn >> 23) & 1) != 0;
    let b = ((insn >> 22) & 1) != 0;
    let w = ((insn >> 21) & 1) != 0;
    let l = ((insn >> 20) & 1) != 0;
    let rn = ((insn >> 16) & 0xF) as usize;
    let rd = ((insn >> 12) & 0xF) as usize;

    let base = cpu.reg_arm(rn);
    let offset = if !i_bit {
        insn & 0xFFF
    } else {
        let rm = (insn & 0xF) as usize;
        let val = cpu.r[rm];
        let amt = (insn >> 7) & 0x1F;
        match (insn >> 5) & 0x3 {
            0 => val << amt,
            1 => {
                if amt == 0 {
                    0
                } else {
                    val >> amt
                }
            }
            2 => {
                if amt == 0 {
                    if (val >> 31) != 0 {
                        0xFFFF_FFFF
                    } else {
                        0
                    }
                } else {
                    ((val as i32) >> amt) as u32
                }
            }
            3 => {
                if amt == 0 {
                    let c = if cpu.flag_c() { 1u32 << 31 } else { 0 };
                    (val >> 1) | c
                } else {
                    val.rotate_right(amt)
                }
            }
            _ => unreachable!(),
        }
    };

    let indexed = if u {
        base.wrapping_add(offset)
    } else {
        base.wrapping_sub(offset)
    };
    let addr = if p { indexed } else { base };

    if l {
        let loaded = if b {
            cpu.mem_read8(bus, addr).map(|v| v as u32)
        } else {
            cpu.mem_read32(bus, addr)
        };
        let Some(val) = loaded else {
            return;
        };
        if (!p || w) && rn != rd {
            cpu.r[rn] = indexed;
        }
        if rd == 15 {
            cpu.set_pc_interwork(val);
        } else {
            cpu.r[rd] = val;
        }
    } else {
        let val = if rd == 15 {
            cpu.r[15].wrapping_add(8)
        } else {
            cpu.r[rd]
        };
        let ok = if b {
            cpu.mem_write8(bus, addr, val as u8)
        } else {
            cpu.mem_write32(bus, addr, val)
        };
        if ok && (!p || w) {
            cpu.r[rn] = indexed;
        }
    }
}

fn exec_extra_ldst(cpu: &mut Cpu, bus: &mut Bus, insn: u32) {
    let p = ((insn >> 24) & 1) != 0;
    let u = ((insn >> 23) & 1) != 0;
    let i_bit = ((insn >> 22) & 1) != 0;
    let w = ((insn >> 21) & 1) != 0;
    let l = ((insn >> 20) & 1) != 0;
    let rn = ((insn >> 16) & 0xF) as usize;
    let rd = ((insn >> 12) & 0xF) as usize;
    let sh = (insn >> 5) & 0x3;

    let base = cpu.reg_arm(rn);
    let offset = if i_bit {
        (((insn >> 8) & 0xF) << 4) | (insn & 0xF)
    } else {
        cpu.r[(insn & 0xF) as usize]
    };

    let indexed = if u {
        base.wrapping_add(offset)
    } else {
        base.wrapping_sub(offset)
    };
    let addr = if p { indexed } else { base };

    match (l, sh) {
        (false, 1) => {
            // STRH
            if cpu.mem_write16(bus, addr, cpu.r[rd] as u16) && (!p || w) {
                cpu.r[rn] = indexed;
            }
        }
        (false, 2) => {
            // LDRD (ARMv5E)
            if let Some(lo) = cpu.mem_read32_aligned(bus, addr) {
                if let Some(hi) = cpu.mem_read32_aligned(bus, addr.wrapping_add(4)) {
                    if !p || w {
                        cpu.r[rn] = indexed;
                    }
                    cpu.r[rd] = lo;
                    if rd + 1 < 16 {
                        cpu.r[rd + 1] = hi;
                    }
                }
            }
        }
        (false, 3) => {
            // STRD (ARMv5E)
            let lo = cpu.r[rd];
            let hi = if rd + 1 < 16 { cpu.r[rd + 1] } else { 0 };
            if cpu.mem_write32(bus, addr, lo)
                && cpu.mem_write32(bus, addr.wrapping_add(4), hi)
                && (!p || w)
            {
                cpu.r[rn] = indexed;
            }
        }
        (true, 1) => {
            // LDRH
            if let Some(v) = cpu.mem_read16(bus, addr) {
                if (!p || w) && rn != rd {
                    cpu.r[rn] = indexed;
                }
                cpu.r[rd] = v as u32;
            }
        }
        (true, 2) => {
            // LDRSB
            if let Some(v) = cpu.mem_read8(bus, addr) {
                if (!p || w) && rn != rd {
                    cpu.r[rn] = indexed;
                }
                cpu.r[rd] = (v as i8 as i32) as u32;
            }
        }
        (true, 3) => {
            // LDRSH
            if let Some(v) = cpu.mem_read16(bus, addr) {
                if (!p || w) && rn != rd {
                    cpu.r[rn] = indexed;
                }
                cpu.r[rd] = (v as i16 as i32) as u32;
            }
        }
        _ => {}
    }
}

fn exec_ldm_stm(cpu: &mut Cpu, bus: &mut Bus, insn: u32) {
    let p = ((insn >> 24) & 1) != 0;
    let u = ((insn >> 23) & 1) != 0;
    let s = ((insn >> 22) & 1) != 0;
    let w = ((insn >> 21) & 1) != 0;
    let l = ((insn >> 20) & 1) != 0;
    let rn = ((insn >> 16) & 0xF) as usize;
    let reg_list = insn & 0xFFFF;
    let count = reg_list.count_ones();
    if count == 0 {
        return;
    }

    let base = cpu.r[rn];
    let bytes = count * 4;
    let start_addr = match (p, u) {
        (false, true) => base,                                      // IA
        (true, true) => base.wrapping_add(4),                       // IB
        (false, false) => base.wrapping_sub(bytes).wrapping_add(4), // DA
        (true, false) => base.wrapping_sub(bytes),                  // DB
    };
    let final_rn = if u {
        base.wrapping_add(bytes)
    } else {
        base.wrapping_sub(bytes)
    };

    let pc_in_list = (reg_list & (1 << 15)) != 0;
    let user_bank = s && (!l || !pc_in_list);
    let saved_mode = cpu.mode();
    if user_bank {
        cpu.switch_mode(MODE_USR);
    }

    let mut addr = start_addr;
    if l {
        let mut loaded_pc: Option<u32> = None;
        for i in 0..16 {
            if (reg_list & (1 << i)) != 0 {
                let Some(val) = cpu.mem_read32_aligned(bus, addr) else {
                    if user_bank {
                        cpu.switch_mode(saved_mode);
                    }
                    return;
                };
                if i == 15 {
                    loaded_pc = Some(val);
                } else {
                    cpu.r[i] = val;
                }
                addr = addr.wrapping_add(4);
            }
        }
        if user_bank {
            cpu.switch_mode(saved_mode);
        }
        if w && (reg_list & (1 << rn)) == 0 {
            cpu.r[rn] = final_rn;
        }
        if let Some(new_pc) = loaded_pc {
            if s {
                let spsr = cpu.spsr;
                cpu.set_cpsr(spsr);
                cpu.set_pc(new_pc);
            } else {
                cpu.set_pc_interwork(new_pc);
            }
        }
    } else {
        for i in 0..16 {
            if (reg_list & (1 << i)) != 0 {
                let val = if i == 15 {
                    cpu.r[15].wrapping_add(8)
                } else {
                    cpu.r[i]
                };
                if !cpu.mem_write32(bus, addr, val) {
                    if user_bank {
                        cpu.switch_mode(saved_mode);
                    }
                    return;
                }
                addr = addr.wrapping_add(4);
            }
        }
        if user_bank {
            cpu.switch_mode(saved_mode);
        }
        if w {
            cpu.r[rn] = final_rn;
        }
    }
}

fn exec_branch(cpu: &mut Cpu, insn: u32) {
    let link = ((insn >> 24) & 1) != 0;
    let imm24 = ((insn & 0x00FF_FFFF) as i32) << 8 >> 6; // sign-extended * 4
    let target = cpu.reg_arm(15).wrapping_add(imm24 as u32);
    if link {
        cpu.r[14] = cpu.r[15].wrapping_add(4);
    }
    cpu.set_pc(target);
}

fn exec_mcr_mrc(cpu: &mut Cpu, insn: u32) {
    let cp_num = (insn >> 8) & 0xF;
    let is_mrc = ((insn >> 20) & 1) != 0;
    let op1 = ((insn >> 21) & 0x7) as u8;
    let crn = ((insn >> 16) & 0xF) as u8;
    let rd = ((insn >> 12) & 0xF) as usize;
    let op2 = ((insn >> 5) & 0x7) as u8;
    let crm = (insn & 0xF) as u8;

    if cp_num == 15 {
        if is_mrc {
            let val = cpu.cp15.mrc(crn, crm, op1, op2);
            if rd == 15 {
                // MRC with Rd=R15 updates NZCV flags from top 4 bits!
                cpu.cpsr = (cpu.cpsr & 0x0FFF_FFFF) | (val & 0xF000_0000);
            } else {
                cpu.r[rd] = val;
            }
        } else {
            let val = cpu.r[rd];
            cpu.cp15.mcr(crn, crm, op1, op2, val);
        }
    }
}
