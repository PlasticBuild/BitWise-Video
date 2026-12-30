use std::{env, fmt::Write, fs, path::PathBuf};

fn main() {
    let ico = include_bytes!("BitWise.ico");
    let n = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    let mut group = ico[..6].to_vec();
    let mut images = vec![];
    let mut asm = String::from(".section .rsrc,\"dr\"\n.p2align 2\n.Lroot:\n");
    // Resource directory offsets are relative to the root. Image addresses use RVA relocations.
    asm.push_str(".long 0,0,0\n.short 0,2\n.long 3,0x80000020,14,0x80000000+48+");
    writeln!(asm, "{}\n.long 0,0,0\n.short 0,{n}", n * 8).unwrap();
    let languages = 32 + 16 + n * 8 + 24;
    for i in 0..=n {
        let id = if i == n { 1 } else { i + 1 };
        if i == n {
            asm.push_str(".long 0,0,0\n.short 0,1\n");
        } else {
            let e = &ico[6 + i * 16..][..16];
            group.extend_from_slice(&e[..12]);
            group.extend_from_slice(&(id as u16).to_le_bytes());
            let size = u32::from_le_bytes(e[8..12].try_into().unwrap()) as usize;
            let offset = u32::from_le_bytes(e[12..16].try_into().unwrap()) as usize;
            images.push(&ico[offset..offset + size]);
        }
        writeln!(asm, ".long {id},0x80000000+{}", languages + i * 24).unwrap();
    }
    images.push(&group);
    for i in 0..=n {
        writeln!(
            asm,
            ".long 0,0,0\n.short 0,1\n.long 1033,{}",
            languages + (n + 1) * 24 + i * 16
        )
        .unwrap();
    }
    for (i, data) in images.iter().enumerate() {
        writeln!(asm, ".rva .Limg{i}\n.long {},0,0", data.len()).unwrap();
    }
    for (i, data) in images.iter().enumerate() {
        writeln!(asm, ".p2align 2\n.Limg{i}:").unwrap();
        for row in data.chunks(40) {
            writeln!(
                asm,
                ".byte {}",
                row.iter().map(u8::to_string).collect::<Vec<_>>().join(",")
            )
            .unwrap();
        }
    }
    asm.push_str(".text\n");
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("icon.s"),
        asm,
    )
    .unwrap();
}
