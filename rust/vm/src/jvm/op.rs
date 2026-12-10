use anyhow::{Context, Ok};
use bytes::Buf;

// https://docs.oracle.com/javase/specs/jvms/se7/html/jvms-6.html

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum Op {
    /// Do nothing.
    Nop,
    /// Push null.
    /// ... -> ..., null
    AconstNull,
    IconstM1,
    Iconst0,
    Iconst1,
    Iconst2,
    Iconst3,
    Iconst4,
    Iconst5,
    Lconst0,
    Lconst1,
    Fconst0,
    Fconst1,
    Fconst2,
    Dconst0,
    Dconst1,
    Bipush {
        byte: u8,
    },
    Sipush {
        bytes: u16,
    },
    Ldc {
        index: u8,
    },
    LdcW {
        index: u16,
    },
    Ldc2W {
        index: u16,
    },
    Iload {
        index: u8,
    },
    Lload {
        index: u8,
    },
    Fload {
        index: u8,
    },
    Dload {
        index: u8,
    },
    Aload {
        index: u8,
    },
    Iload0,
    Iload1,
    Iload2,
    Iload3,
    Lload0,
    Lload1,
    Lload2,
    Lload3,
    Fload0,
    Fload1,
    Fload2,
    Fload3,
    Dload0,
    Dload1,
    Dload2,
    Dload3,
    Aload0,
    Aload1,
    Aload2,
    Aload3,
    Iaload,
    Laload,
    Faload,
    Daload,
    Aaload,
    Baload,
    Caload,
    Saload,
    Istore {
        index: u8,
    },
    Lstore {
        index: u8,
    },
    Fstore {
        index: u8,
    },
    Dstore {
        index: u8,
    },
    Astore {
        index: u8,
    },
    Istore0,
    Istore1,
    Istore2,
    Istore3,
    Lstore0,
    Lstore1,
    Lstore2,
    Lstore3,
    Fstore0,
    Fstore1,
    Fstore2,
    Fstore3,
    Dstore0,
    Dstore1,
    Dstore2,
    Dstore3,
    Astore0,
    Astore1,
    Astore2,
    Astore3,
    Iastore,
    Lastore,
    Fastore,
    Dastore,
    Aastore,
    Bastore,
    Castore,
    Sastore,
    Pop,
    Pop2,
    Dup,
    DupX1,
    DupX2,
    Dup2,
    Dup2X1,
    Dup2X2,
    Swap,
    Iadd,
    Ladd,
    Fadd,
    Dadd,
    Isub,
    Lsub,
    Fsub,
    Dsub,
    Imul,
    Lmul,
    Fmul,
    Dmul,
    Idiv,
    Ldiv,
    Fdiv,
    Ddiv,
    Irem,
    Lrem,
    Frem,
    Drem,
    Ineg,
    Lneg,
    Fneg,
    Dneg,
    Ishl,
    Lshl,
    Ishr,
    Lshr,
    Iushr,
    Lushr,
    Iand,
    Land,
    Ior,
    Lor,
    Ixor,
    Lxor,
    Iinc {
        index: u8,
        constant: i8,
    },
    I2L,
    I2F,
    I2D,
    L2I,
    L2F,
    L2D,
    F2I,
    F2L,
    F2D,
    D2I,
    D2L,
    D2F,
    I2B,
    I2C,
    I2S,
    Lcmp,
    Fcmpl,
    Fcmpg,
    Dcmpl,
    Dcmpg,
    Ifeq {
        branch: i16,
    },
    Ifne {
        branch: i16,
    },
    Iflt {
        branch: i16,
    },
    Ifge {
        branch: i16,
    },
    Ifgt {
        branch: i16,
    },
    Ifle {
        branch: i16,
    },
    IfIcmpeq {
        branch: i16,
    },
    IfIcmpne {
        branch: i16,
    },
    IfIcmplt {
        branch: i16,
    },
    IfIcmpge {
        branch: i16,
    },
    IfIcmpgt {
        branch: i16,
    },
    IfIcmple {
        branch: i16,
    },
    IfAcmpeq {
        branch: i16,
    },
    IfAcmpne {
        branch: i16,
    },
    Goto {
        branch: i16,
    },
    Jsr {
        branch: i16,
    },
    Ret {
        index: u8,
    },
    Tableswitch {
        default: i32,
        low: i32,
        high: i32,
        jump_offsets: Vec<i32>,
    },
    Lookupswitch {
        default: i32,
        npairs: i32,
        match_offsets: Vec<(i32, i32)>,
    },
    Ireturn,
    Lreturn,
    Freturn,
    Dreturn,
    Areturn,
    Return,
    /// A getstatic instruction with operand CP is type safe iff CP refers to
    /// a constant pool entry denoting a field whose declared type is FieldType,
    /// and one can validly push FieldType on the incoming operand stack
    /// yielding the outgoing type state.
    GetStatic {
        index: u16,
    },
    PutStatic {
        index: u16,
    },
    GetField {
        index: u16,
    },
    PutField {
        index: u16,
    },
    InvokeVirtual {
        index: u16,
    },
    /// Invoke instance method; special handling for superclass, private,
    /// and instance initialization method invocations.
    /// objectref, [arg1, [arg2 ...]] -> ...
    InvokeSpecial {
        /// cp[index] must be a method reference
        index: u16,
    },
    InvokeStatic {
        index: u16,
    },
    Invokeinterface {
        index: u16,
        count: u8,
    },
    Invokedynamic {
        index: u16,
    },
    New {
        index: u16,
    },
    Newarray {
        atype: u8,
    },
    Anewarray {
        index: u16,
    },
    Arraylength,
    Athrow,
    Checkcast {
        index: u16,
    },
    Instanceof {
        index: u16,
    },
    Monitorenter,
    Monitorexit,
    Wide {
        modified_opcode: Box<Op>,
    },
    Multianewarray {
        index: u16,
        dimensions: u8,
    },
    Ifnull {
        branch: i16,
    },
    Ifnonnull {
        branch: i16,
    },
    GotoW {
        branch: i32,
    },
    JsrW {
        branch: i32,
    },
}

pub fn next_op(bcode: &[u8]) -> anyhow::Result<(Op, usize)> {
    next_op_at(bcode, 0)
}

pub(super) fn next_op_at(bcode: &[u8], pc: usize) -> anyhow::Result<(Op, usize)> {
    let instruction = bcode.get(pc..).context("invalid pc")?;
    let mut rest = instruction;
    let opcode = rest.try_get_u8().context("invalid pc")?;

    let op = match opcode {
        0x00 => Op::Nop,
        0x01 => Op::AconstNull,
        0x02 => Op::IconstM1,
        0x03 => Op::Iconst0,
        0x04 => Op::Iconst1,
        0x05 => Op::Iconst2,
        0x06 => Op::Iconst3,
        0x07 => Op::Iconst4,
        0x08 => Op::Iconst5,
        0x10 => Op::Bipush {
            byte: rest.try_get_u8().context("invalid op")?,
        },
        0x11 => Op::Sipush {
            bytes: rest.try_get_u16().context("invalid op")?,
        },
        0x12 => Op::Ldc {
            index: rest.try_get_u8().context("invalid op")?,
        },
        0x13 => Op::LdcW {
            index: rest.try_get_u16()?,
        },
        0x14 => Op::Ldc2W {
            index: rest.try_get_u16()?,
        },
        0x15 => Op::Iload {
            index: rest.try_get_u8()?,
        },
        0x18 => Op::Dload {
            index: rest.try_get_u8()?,
        },
        0x19 => Op::Aload {
            index: rest.try_get_u8()?,
        },
        0x1a => Op::Iload0,
        0x1b => Op::Iload1,
        0x1c => Op::Iload2,
        0x1d => Op::Iload3,
        0x26 => Op::Dload0,
        0x27 => Op::Dload1,
        0x28 => Op::Dload2,
        0x29 => Op::Dload3,
        0x2a => Op::Aload0,
        0x2b => Op::Aload1,
        0x2c => Op::Aload2,
        0x2d => Op::Aload3,
        0x2e => Op::Iaload,
        0x32 => Op::Aaload,
        0x33 => Op::Baload,
        0x35 => Op::Saload,
        0x36 => Op::Istore {
            index: rest.try_get_u8()?,
        },
        0x39 => Op::Dstore {
            index: rest.try_get_u8()?,
        },
        0x3a => Op::Astore {
            index: rest.try_get_u8()?,
        },
        0x3b => Op::Istore0,
        0x3c => Op::Istore1,
        0x3d => Op::Istore2,
        0x3e => Op::Istore3,
        0x47 => Op::Dstore0,
        0x48 => Op::Dstore1,
        0x49 => Op::Dstore2,
        0x4a => Op::Dstore3,
        0x4b => Op::Astore0,
        0x4c => Op::Astore1,
        0x4d => Op::Astore2,
        0x4e => Op::Astore3,
        0x4f => Op::Iastore,
        0x53 => Op::Aastore,
        0x54 => Op::Bastore,
        0x56 => Op::Sastore,
        0x57 => Op::Pop,
        0x59 => Op::Dup,
        0x5c => Op::Dup2,
        0x5d => Op::Dup2X1,
        0x60 => Op::Iadd,
        0x64 => Op::Isub,
        0x68 => Op::Imul,
        0x6a => Op::Fmul,
        0x6b => Op::Dmul,
        0x6c => Op::Idiv,
        0x6e => Op::Fdiv,
        0x6f => Op::Ddiv,
        0x70 => Op::Irem,
        0x74 => Op::Ineg,
        0x84 => Op::Iinc {
            index: rest.try_get_u8().context("invalid op")?,
            constant: rest.try_get_i8().context("invalid op")?,
        },
        0x85 => Op::I2L,
        0x86 => Op::I2F,
        0x87 => Op::I2D,
        0x8d => Op::F2D,
        0x8e => Op::D2I,
        0x93 => Op::I2S,
        0x99 => Op::Ifeq {
            branch: rest.try_get_i16()?,
        },
        0x9a => Op::Ifne {
            branch: rest.try_get_i16()?,
        },
        0x9b => Op::Iflt {
            branch: rest.try_get_i16()?,
        },
        0x9c => Op::Ifge {
            branch: rest.try_get_i16()?,
        },
        0x9d => Op::Ifgt {
            branch: rest.try_get_i16()?,
        },
        0x9e => Op::Ifle {
            branch: rest.try_get_i16()?,
        },
        0x9f => Op::IfIcmpeq {
            branch: rest.try_get_i16()?,
        },
        0xa0 => Op::IfIcmpne {
            branch: rest.try_get_i16()?,
        },
        0xa1 => Op::IfIcmplt {
            branch: rest.try_get_i16()?,
        },
        0xa2 => Op::IfIcmpge {
            branch: rest.try_get_i16().context("invalid op")?,
        },
        0xa3 => Op::IfIcmpgt {
            branch: rest.try_get_i16()?,
        },
        0xa4 => Op::IfIcmple {
            branch: rest.try_get_i16()?,
        },
        0xa7 => Op::Goto {
            branch: rest.try_get_i16().context("invalid op")?,
        },
        0xaa | 0xab => {
            // The default offset starts at a four-byte boundary in the method.
            let padding = 3 - pc % 4;
            anyhow::ensure!(rest.len() >= padding, "truncated switch padding");
            rest.advance(padding);
            let default = rest.try_get_i32()?;
            if opcode == 0xaa {
                let low = rest.try_get_i32()?;
                let high = rest.try_get_i32()?;
                anyhow::ensure!(low <= high, "invalid tableswitch bounds");
                let count = i64::from(high) - i64::from(low) + 1;
                anyhow::ensure!(
                    count <= (rest.len() / 4) as i64,
                    "truncated tableswitch offsets"
                );
                let jump_offsets = (0..count)
                    .map(|_| rest.try_get_i32())
                    .collect::<Result<_, _>>()?;
                Op::Tableswitch {
                    default,
                    low,
                    high,
                    jump_offsets,
                }
            } else {
                let npairs = rest.try_get_i32()?;
                let count = usize::try_from(npairs).context("negative lookupswitch pair count")?;
                anyhow::ensure!(count <= rest.len() / 8, "truncated lookupswitch pairs");
                let mut match_offsets = Vec::with_capacity(count);
                for _ in 0..count {
                    match_offsets.push((rest.try_get_i32()?, rest.try_get_i32()?));
                }
                Op::Lookupswitch {
                    default,
                    npairs,
                    match_offsets,
                }
            }
        }
        0xac => Op::Ireturn,
        0xad => Op::Lreturn,
        0xae => Op::Freturn,
        0xaf => Op::Dreturn,
        0xb0 => Op::Areturn,
        0xb1 => Op::Return,
        0xb2 => Op::GetStatic {
            index: rest.try_get_u16().context("invalid op")?,
        },
        0xb3 => Op::PutStatic {
            index: rest.try_get_u16()?,
        },
        0xb4 => Op::GetField {
            index: rest.try_get_u16().context("invalid op")?,
        },
        0xb5 => Op::PutField {
            index: rest.try_get_u16().context("invalid op")?,
        },
        0xb6 => {
            let index = rest.try_get_u16().context("invalid op")?;
            Op::InvokeVirtual { index }
        }
        0xb7 => {
            let index = rest.try_get_u16().context("invalid op")?;
            Op::InvokeSpecial { index }
        }
        0xb8 => {
            let index = rest.try_get_u16().context("invalid op")?;
            Op::InvokeStatic { index }
        }
        0xb9 => {
            let index = rest.try_get_u16()?;
            let count = rest.try_get_u8()?;
            anyhow::ensure!(
                count != 0 && rest.try_get_u8()? == 0,
                "invalid invokeinterface operands"
            );
            Op::Invokeinterface { index, count }
        }
        0xbb => Op::New {
            index: rest.try_get_u16().context("invalid op")?,
        },
        0xbc => Op::Newarray {
            atype: rest.try_get_u8()?,
        },
        0xbd => Op::Anewarray {
            index: rest.try_get_u16()?,
        },
        0xbe => Op::Arraylength,
        0xbf => Op::Athrow,
        0xc5 => Op::Multianewarray {
            index: rest.try_get_u16()?,
            dimensions: rest.try_get_u8()?,
        },
        0xc6 => Op::Ifnull {
            branch: rest.try_get_i16()?,
        },
        0xc7 => Op::Ifnonnull {
            branch: rest.try_get_i16()?,
        },
        _ => anyhow::bail!("unsupported opcode: 0x{opcode:02x}"),
    };

    Ok((op, instruction.len() - rest.len()))
}
