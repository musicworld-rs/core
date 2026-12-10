use crate::cpu::{add_with_carry, Cpu, FLAG_T, MODE_SVC};
use crate::mem::Bus;

pub fn exec_thumb(cpu: &mut Cpu, bus: &mut Bus, insn: u16) {
    let top3 = insn >> 13;
    match top3 {
        0b000 => {
            let op = (insn >> 11) & 0x3;
            if op == 0b11 {
                // Format 2: ADD/SUB reg or 3-bit imm
                let i = ((insn >> 10) & 1) != 0;
                let sub = ((insn >> 9) & 1) != 0;
                let rn_or_imm = ((insn >> 6) & 0x7) as u32;
                let rs = ((insn >> 3) & 0x7) as usize;
                let rd = (insn & 0x7) as usize;
                let a = cpu.r[rs];
                let b = if i {
                    rn_or_imm
                } else {
                    cpu.r[rn_or_imm as usize]
                };
                let (res, c, v) = if sub {
                    add_with_carry(a, !b, true)
                } else {
                    add_with_carry(a, b, false)
                };
                cpu.r[rd] = res;
                cpu.set_nz(res);
                cpu.set_c(c);
                cpu.set_v(v);
            } else {
                // Format 1: LSL/LSR/ASR immediate
                let imm = ((insn >> 6) & 0x1F) as u32;
                let rs = ((insn >> 3) & 0x7) as usize;
                let rd = (insn & 0x7) as usize;
                let val = cpu.r[rs];
                let (res, c) = match op {
                    0 => {
                        if imm == 0 {
                            (val, cpu.flag_c())
                        } else {
                            (val << imm, ((val >> (32 - imm)) & 1) != 0)
                        }
                    }
                    1 => {
                        if imm == 0 {
                            (0, (val >> 31) != 0)
                        } else {
                            (val >> imm, ((val >> (imm - 1)) & 1) != 0)
                        }
                    }
                    2 => {
                        if imm == 0 {
                            let s = (val >> 31) != 0;
                            (if s { 0xFFFF_FFFF } else { 0 }, s)
                        } else {
                            (((val as i32) >> imm) as u32, ((val >> (imm - 1)) & 1) != 0)
                        }
                    }
                    _ => unreachable!(),
                };
                cpu.r[rd] = res;
                cpu.set_nz(res);
                cpu.set_c(c);
            }
        }
        0b001 => {
            // Format 3: MOV/CMP/ADD/SUB immediate8
            let op = (insn >> 11) & 0x3;
            let rd = ((insn >> 8) & 0x7) as usize;
            let imm = (insn & 0xFF) as u32;
            match op {
                0 => {
                    cpu.r[rd] = imm;
                    cpu.set_nz(imm);
                }
                1 => {
                    let (res, c, v) = add_with_carry(cpu.r[rd], !imm, true);
                    cpu.set_nz(res);
                    cpu.set_c(c);
                    cpu.set_v(v);
                }
                2 => {
                    let (res, c, v) = add_with_carry(cpu.r[rd], imm, false);
                    cpu.r[rd] = res;
                    cpu.set_nz(res);
                    cpu.set_c(c);
                    cpu.set_v(v);
                }
                3 => {
                    let (res, c, v) = add_with_carry(cpu.r[rd], !imm, true);
                    cpu.r[rd] = res;
                    cpu.set_nz(res);
                    cpu.set_c(c);
                    cpu.set_v(v);
                }
                _ => unreachable!(),
            }
        }
        0b010 => {
            let sub = (insn >> 10) & 0x7;
            if sub == 0b000 {
                // Format 4: ALU operations
                exec_thumb_alu(cpu, insn);
            } else if sub == 0b001 {
                // Format 5: Hi register ops / BX / BLX
                let op = (insn >> 8) & 0x3;
                let h1 = ((insn >> 7) & 1) as usize;
                let h2 = ((insn >> 6) & 1) as usize;
                let rs = (((insn >> 3) & 0x7) as usize) | (h2 << 3);
                let rd = ((insn & 0x7) as usize) | (h1 << 3);
                let b = cpu.reg_thumb(rs);
                match op {
                    0 => {
                        // ADD
                        let res = cpu.reg_thumb(rd).wrapping_add(b);
                        if rd == 15 {
                            cpu.set_pc(res);
                        } else {
                            cpu.r[rd] = res;
                        }
                    }
                    1 => {
                        // CMP
                        let (res, c, v) = add_with_carry(cpu.reg_thumb(rd), !b, true);
                        cpu.set_nz(res);
                        cpu.set_c(c);
                        cpu.set_v(v);
                    }
                    2 => {
                        // MOV
                        if rd == 15 {
                            cpu.set_pc(b);
                        } else {
                            cpu.r[rd] = b;
                        }
                    }
                    3 => {
                        // BX (h1 == 0) / BLX (h1 == 1)
                        if h1 != 0 {
                            cpu.r[14] = cpu.r[15].wrapping_add(2) | 1;
                        }
                        cpu.set_pc_interwork(b);
                    }
                    _ => unreachable!(),
                }
            } else if (sub & 0b110) == 0b010 {
                // Format 6: PC-relative LDR
                let rd = ((insn >> 8) & 0x7) as usize;
                let imm = ((insn & 0xFF) as u32) << 2;
                let addr = (cpu.reg_thumb(15) & !3).wrapping_add(imm);
                if let Some(v) = cpu.mem_read32(bus, addr) {
                    cpu.r[rd] = v;
                }
            } else {
                // Formats 7 & 8: Load/Store register offset
                let ro = ((insn >> 6) & 0x7) as usize;
                let rb = ((insn >> 3) & 0x7) as usize;
                let rd = (insn & 0x7) as usize;
                let addr = cpu.r[rb].wrapping_add(cpu.r[ro]);
                let op = (insn >> 9) & 0x7;
                match op {
                    0b000 => {
                        cpu.mem_write32(bus, addr, cpu.r[rd]);
                    }
                    0b001 => {
                        cpu.mem_write16(bus, addr, cpu.r[rd] as u16);
                    }
                    0b010 => {
                        cpu.mem_write8(bus, addr, cpu.r[rd] as u8);
                    }
                    0b011 => {
                        if let Some(v) = cpu.mem_read8(bus, addr) {
                            cpu.r[rd] = (v as i8 as i32) as u32;
                        }
                    }
                    0b100 => {
                        if let Some(v) = cpu.mem_read32(bus, addr) {
                            cpu.r[rd] = v;
                        }
                    }
                    0b101 => {
                        if let Some(v) = cpu.mem_read16(bus, addr) {
                            cpu.r[rd] = v as u32;
                        }
                    }
                    0b110 => {
                        if let Some(v) = cpu.mem_read8(bus, addr) {
                            cpu.r[rd] = v as u32;
                        }
                    }
                    0b111 => {
                        if let Some(v) = cpu.mem_read16(bus, addr) {
                            cpu.r[rd] = (v as i16 as i32) as u32;
                        }
                    }
                    _ => unreachable!(),
                }
            }
        }
        0b011 => {
            // Format 9: Load/Store immediate offset (word/byte)
            let b = ((insn >> 12) & 1) != 0;
            let l = ((insn >> 11) & 1) != 0;
            let imm = ((insn >> 6) & 0x1F) as u32;
            let rb = ((insn >> 3) & 0x7) as usize;
            let rd = (insn & 0x7) as usize;
            let addr = cpu.r[rb].wrapping_add(if b { imm } else { imm << 2 });
            match (b, l) {
                (false, false) => {
                    cpu.mem_write32(bus, addr, cpu.r[rd]);
                }
                (false, true) => {
                    if let Some(v) = cpu.mem_read32(bus, addr) {
                        cpu.r[rd] = v;
                    }
                }
                (true, false) => {
                    cpu.mem_write8(bus, addr, cpu.r[rd] as u8);
                }
                (true, true) => {
                    if let Some(v) = cpu.mem_read8(bus, addr) {
                        cpu.r[rd] = v as u32;
                    }
                }
            }
        }
        0b100 => {
            if ((insn >> 12) & 1) == 0 {
                // Format 10: Load/Store halfword immediate
                let l = ((insn >> 11) & 1) != 0;
                let imm = (((insn >> 6) & 0x1F) as u32) << 1;
                let rb = ((insn >> 3) & 0x7) as usize;
                let rd = (insn & 0x7) as usize;
                let addr = cpu.r[rb].wrapping_add(imm);
                if l {
                    if let Some(v) = cpu.mem_read16(bus, addr) {
                        cpu.r[rd] = v as u32;
                    }
                } else {
                    cpu.mem_write16(bus, addr, cpu.r[rd] as u16);
                }
            } else {
                // Format 11: SP-relative Load/Store
                let l = ((insn >> 11) & 1) != 0;
                let rd = ((insn >> 8) & 0x7) as usize;
                let imm = ((insn & 0xFF) as u32) << 2;
                let addr = cpu.r[13].wrapping_add(imm);
                if l {
                    if let Some(v) = cpu.mem_read32(bus, addr) {
                        cpu.r[rd] = v;
                    }
                } else {
                    cpu.mem_write32(bus, addr, cpu.r[rd]);
                }
            }
        }
        0b101 => {
            if ((insn >> 12) & 1) == 0 {
                // Format 12: Load address (ADD Rd, PC/SP, #imm8*4)
                let sp = ((insn >> 11) & 1) != 0;
                let rd = ((insn >> 8) & 0x7) as usize;
                let imm = ((insn & 0xFF) as u32) << 2;
                let base = if sp {
                    cpu.r[13]
                } else {
                    cpu.reg_thumb(15) & !3
                };
                cpu.r[rd] = base.wrapping_add(imm);
            } else {
                // Miscellaneous 16-bit instructions
                let op = (insn >> 8) & 0xF;
                if op == 0x0 {
                    // Format 13: ADD/SUB SP, #imm7*4
                    let sub = ((insn >> 7) & 1) != 0;
                    let imm = ((insn & 0x7F) as u32) << 2;
                    cpu.r[13] = if sub {
                        cpu.r[13].wrapping_sub(imm)
                    } else {
                        cpu.r[13].wrapping_add(imm)
                    };
                } else if (op & 0x6) == 0x4 {
                    // Format 14: PUSH / POP
                    let is_pop = ((insn >> 11) & 1) != 0;
                    let r_bit = ((insn >> 8) & 1) != 0;
                    let rlist = (insn & 0xFF) as u32;
                    if !is_pop {
                        // PUSH {rlist, LR?}
                        let count = rlist.count_ones() + (r_bit as u32);
                        let new_sp = cpu.r[13].wrapping_sub(count * 4);
                        let mut addr = new_sp;
                        for i in 0..8 {
                            if (rlist & (1 << i)) != 0 {
                                if !cpu.mem_write32(bus, addr, cpu.r[i]) {
                                    return;
                                }
                                addr = addr.wrapping_add(4);
                            }
                        }
                        if r_bit && !cpu.mem_write32(bus, addr, cpu.r[14]) {
                            return;
                        }
                        cpu.r[13] = new_sp;
                    } else {
                        // POP {rlist, PC?}
                        let mut addr = cpu.r[13];
                        for i in 0..8 {
                            if (rlist & (1 << i)) != 0 {
                                let Some(v) = cpu.mem_read32_aligned(bus, addr) else {
                                    return;
                                };
                                cpu.r[i] = v;
                                addr = addr.wrapping_add(4);
                            }
                        }
                        if r_bit {
                            let Some(v) = cpu.mem_read32_aligned(bus, addr) else {
                                return;
                            };
                            addr = addr.wrapping_add(4);
                            cpu.r[13] = addr;
                            cpu.set_pc_interwork(v);
                        } else {
                            cpu.r[13] = addr;
                        }
                    }
                } else if op == 0xE {
                    println!("[CPU] Thumb BKPT at 0x{:08X}", cpu.r[15]);
                }
            }
        }
        0b110 => {
            if ((insn >> 12) & 1) == 0 {
                // Format 15: STMIA / LDMIA
                let l = ((insn >> 11) & 1) != 0;
                let rb = ((insn >> 8) & 0x7) as usize;
                let rlist = (insn & 0xFF) as u32;
                let mut addr = cpu.r[rb];
                if l {
                    for i in 0..8 {
                        if (rlist & (1 << i)) != 0 {
                            let Some(v) = cpu.mem_read32_aligned(bus, addr) else {
                                return;
                            };
                            cpu.r[i] = v;
                            addr = addr.wrapping_add(4);
                        }
                    }
                    if (rlist & (1 << rb)) == 0 {
                        cpu.r[rb] = addr;
                    }
                } else {
                    for i in 0..8 {
                        if (rlist & (1 << i)) != 0 {
                            if !cpu.mem_write32(bus, addr, cpu.r[i]) {
                                return;
                            }
                            addr = addr.wrapping_add(4);
                        }
                    }
                    cpu.r[rb] = addr;
                }
            } else {
                let cond = ((insn >> 8) & 0xF) as u32;
                if cond == 0xF {
                    // SWI
                    cpu.swi_count += 1;
                    let pc = cpu.r[15];
                    let imm = insn & 0xFF;
                    if cpu.swi_count <= 20 {
                        println!("[CPU] Thumb SWI #0x{:X} at 0x{:08X}", imm, pc);
                    }
                    cpu.take_exception(MODE_SVC, 0x08, pc.wrapping_add(2), false);
                } else if cond < 0xE {
                    // Format 16: Conditional branch
                    if cpu.cond_passed(cond) {
                        let off = ((insn & 0xFF) as i8 as i32) << 1;
                        let target = cpu.reg_thumb(15).wrapping_add(off as u32);
                        cpu.set_pc(target);
                    }
                }
            }
        }
        0b111 => {
            let op = (insn >> 11) & 0x3;
            match op {
                0b00 => {
                    // Format 18: Unconditional B
                    let off = (((insn & 0x7FF) as i32) << 21) >> 20;
                    let target = cpu.reg_thumb(15).wrapping_add(off as u32);
                    cpu.set_pc(target);
                }
                0b10 => {
                    // Format 19 prefix: LR = PC + 4 + (sign_ext(imm11) << 12)
                    let off = (((insn & 0x7FF) as i32) << 21) >> 9;
                    cpu.r[14] = cpu.reg_thumb(15).wrapping_add(off as u32);
                }
                0b11 => {
                    // Format 19 suffix: BL
                    let off = ((insn & 0x7FF) as u32) << 1;
                    let target = cpu.r[14].wrapping_add(off);
                    cpu.r[14] = cpu.r[15].wrapping_add(2) | 1;
                    cpu.set_pc(target);
                }
                0b01 => {
                    // Format 19 suffix: BLX (to ARM!)
                    let off = ((insn & 0x7FF) as u32) << 1;
                    let target = cpu.r[14].wrapping_add(off) & !3;
                    cpu.r[14] = cpu.r[15].wrapping_add(2) | 1;
                    cpu.cpsr &= !FLAG_T;
                    cpu.r[15] = target;
                    cpu.branched = true;
                }
                _ => unreachable!(),
            }
        }
        _ => unreachable!(),
    }
}

fn exec_thumb_alu(cpu: &mut Cpu, insn: u16) {
    let op = (insn >> 6) & 0xF;
    let rs = ((insn >> 3) & 0x7) as usize;
    let rd = (insn & 0x7) as usize;
    let a = cpu.r[rd];
    let b = cpu.r[rs];

    match op {
        0x0 => {
            let r = a & b;
            cpu.r[rd] = r;
            cpu.set_nz(r);
        }
        0x1 => {
            let r = a ^ b;
            cpu.r[rd] = r;
            cpu.set_nz(r);
        }
        0x2 => {
            // LSL
            let amt = b & 0xFF;
            let (r, c) = if amt == 0 {
                (a, cpu.flag_c())
            } else if amt < 32 {
                (a << amt, ((a >> (32 - amt)) & 1) != 0)
            } else if amt == 32 {
                (0, (a & 1) != 0)
            } else {
                (0, false)
            };
            cpu.r[rd] = r;
            cpu.set_nz(r);
            cpu.set_c(c);
        }
        0x3 => {
            // LSR
            let amt = b & 0xFF;
            let (r, c) = if amt == 0 {
                (a, cpu.flag_c())
            } else if amt < 32 {
                (a >> amt, ((a >> (amt - 1)) & 1) != 0)
            } else if amt == 32 {
                (0, (a >> 31) != 0)
            } else {
                (0, false)
            };
            cpu.r[rd] = r;
            cpu.set_nz(r);
            cpu.set_c(c);
        }
        0x4 => {
            // ASR
            let amt = b & 0xFF;
            let (r, c) = if amt == 0 {
                (a, cpu.flag_c())
            } else if amt < 32 {
                (((a as i32) >> amt) as u32, ((a >> (amt - 1)) & 1) != 0)
            } else {
                let s = (a >> 31) != 0;
                (if s { 0xFFFF_FFFF } else { 0 }, s)
            };
            cpu.r[rd] = r;
            cpu.set_nz(r);
            cpu.set_c(c);
        }
        0x5 => {
            let (r, c, v) = add_with_carry(a, b, cpu.flag_c());
            cpu.r[rd] = r;
            cpu.set_nz(r);
            cpu.set_c(c);
            cpu.set_v(v);
        }
        0x6 => {
            let (r, c, v) = add_with_carry(a, !b, cpu.flag_c());
            cpu.r[rd] = r;
            cpu.set_nz(r);
            cpu.set_c(c);
            cpu.set_v(v);
        }
        0x7 => {
            // ROR
            let amt = b & 0xFF;
            let (r, c) = if amt == 0 {
                (a, cpu.flag_c())
            } else {
                let m = amt & 31;
                if m == 0 {
                    (a, (a >> 31) != 0)
                } else {
                    let v = a.rotate_right(m);
                    (v, (v >> 31) != 0)
                }
            };
            cpu.r[rd] = r;
            cpu.set_nz(r);
            cpu.set_c(c);
        }
        0x8 => cpu.set_nz(a & b), // TST
        0x9 => {
            // NEG
            let (r, c, v) = add_with_carry(0, !b, true);
            cpu.r[rd] = r;
            cpu.set_nz(r);
            cpu.set_c(c);
            cpu.set_v(v);
        }
        0xA => {
            // CMP
            let (r, c, v) = add_with_carry(a, !b, true);
            cpu.set_nz(r);
            cpu.set_c(c);
            cpu.set_v(v);
        }
        0xB => {
            // CMN
            let (r, c, v) = add_with_carry(a, b, false);
            cpu.set_nz(r);
            cpu.set_c(c);
            cpu.set_v(v);
        }
        0xC => {
            let r = a | b;
            cpu.r[rd] = r;
            cpu.set_nz(r);
        }
        0xD => {
            let r = a.wrapping_mul(b);
            cpu.r[rd] = r;
            cpu.set_nz(r);
        }
        0xE => {
            let r = a & !b;
            cpu.r[rd] = r;
            cpu.set_nz(r);
        }
        0xF => {
            let r = !b;
            cpu.r[rd] = r;
            cpu.set_nz(r);
        }
        _ => unreachable!(),
    }
}
