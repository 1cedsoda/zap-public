//! Parts with hundreds of terminals whose names follow a rule: FPGAs with their banks.

use super::*;

const TITLES: [T; 2] = [
    T {
        en: "Field-Programmable Gate Array",
        zh: "现场可编程门阵列",
        ja: "フィールドプログラマブルゲートアレイ",
        de: "Feldprogrammierbares Gate-Array",
        seen: "",
    },
    T {
        en: "Complex Programmable Logic Device",
        zh: "复杂可编程逻辑器件",
        ja: "複合プログラマブルロジックデバイス",
        de: "Komplexer programmierbarer Logikbaustein",
        seen: "",
    },
];

/// Pins that load or test the device and are never free for the user.
const DEDICATED: [(&str, Kind); 9] = [
    ("TCK", Kind::In),
    ("TMS", Kind::In),
    ("TDI", Kind::In),
    ("TDO", Kind::Out),
    ("DONE", Kind::Io),
    ("!PROGRAM", Kind::In),
    ("!INIT", Kind::Io),
    ("M0", Kind::In),
    ("M1", Kind::In),
];

const BANK: T = T {
    en: "Bank|I/O bank",
    zh: "组",
    ja: "バンク",
    de: "Bank",
    seen: "",
};
const USE: T = T {
    en: "Use|Pin usage",
    zh: "用途",
    ja: "用途",
    de: "Verwendung",
    seen: "",
};
const USES: [(&str, T); 3] = [
    (
        "use_user",
        T {
            en: "User I/O",
            zh: "用户I/O",
            ja: "ユーザーI/O",
            de: "Anwender-I/O",
            seen: "",
        },
    ),
    (
        "use_dedicated",
        T {
            en: "Dedicated",
            zh: "专用",
            ja: "専用",
            de: "Fest belegt",
            seen: "",
        },
    ),
    (
        "use_both",
        T {
            en: "Dual-purpose",
            zh: "双用途",
            ja: "兼用",
            de: "Doppelt genutzt",
            seen: "",
        },
    ),
];

fn by_bank(ctx: &mut Ctx, vs: &[Variant], drawing: bool) -> Vec<Group> {
    let part = Part {
        number: String::new(),
        title: String::new(),
        variants: vs.to_vec(),
        ratings: vec![],
        orders: vec![],
        class: "ic",
    };
    let mut out = Vec::new();
    if drawing {
        let v = figure(ctx, &part, 0);
        out.push(Group::new(Slot::Pins, ctx.c(&words::PINOUT), vec![v]));
    }
    let ctx = &*ctx;
    // The last figure of a name of the banks: IO_L3P_2, V_{CCO_2}.
    let bank = |s: &Signal| {
        let of = s.name.contains("IO_L") || s.name.contains("CCO_");
        let digit = s.name.trim_end_matches('}').chars().last()?;
        of.then(|| ("group", digit.to_string()))
    };
    let usage = |s: &Signal| {
        let k = match s.kind {
            Kind::Io if s.name.contains("_CFG") => 2,
            Kind::Io if s.name.contains("IO_L") => 0,
            _ => 1,
        };
        Some((USES[k].0, ctx.one(&USES[k].1)))
    };
    let mut beside = vec![Beside {
        head: ctx.c(&BANK),
        of: &bank,
    }];
    // Two sets of four columns still fit on a page.
    if !ctx.k.is_multiple_of(3) {
        beside.push(Beside {
            head: ctx.c(&USE),
            of: &usage,
        });
    }
    let t = banked(ctx, &part, 2, &beside);
    out.push(Group::new(Slot::Pins, ctx.c(&words::PINS), vec![t]));
    out
}
pub fn fpga(ctx: &mut Ctx) -> Made {
    let l = scheme(ctx);
    let large = ctx.flip(0.6);
    let package = if large {
        let side = ctx.rng.range(12, 17) as u32;
        package::large_grid(&mut ctx.rng, l, side)
    } else {
        let want = Want {
            family: Family::Qfp,
            min: 100,
            max: 176,
        };
        package::from_table(&mut ctx.rng, &want, l, false)
    };
    let n = package.terminals as usize;
    let banks = if n > 200 { 6 } else { 4 };
    let mut v: Vec<Signal> = Vec::new();
    for (raw, kind) in DEDICATED {
        v.push(ctx.naming().plain(raw, kind, ""));
    }
    for i in 0..n / 12 {
        v.push(ctx.naming().plain("GND", Kind::Ground, ""));
        if i % 2 == 0 {
            v.push(ctx.naming().plain("V_{CCINT}", Kind::Power, ""));
        }
    }
    let each = (n - v.len()) / banks;
    let left = (n - v.len()) % banks;
    let mut io: Vec<Signal> = Vec::new();
    for b in 0..banks {
        let supplies = (each / 12).max(1);
        for _ in 0..supplies {
            let name = format!("V_{{CCO_{b}}}");
            io.push(ctx.naming().plain(&name, Kind::Power, ""));
        }
        let count = each - supplies + usize::from(b < left);
        for i in 0..count {
            let half = if i % 2 == 0 { "P" } else { "N" };
            // The first pairs of a bank take a clock as well.
            let clock = match i {
                0..4 => "_GCLK",
                // Read while the device loads itself, free afterwards.
                4..6 if b == 0 => "_CFG",
                _ => "",
            };
            let name = format!("IO_L{}{half}{clock}_{b}", i / 2 + 1);
            io.push(ctx.naming().plain(&name, Kind::Io, ""));
        }
    }
    // The pairs of a bank lie together, supplies and dedicated pins between them.
    let gap = (io.len() / v.len()).max(1);
    ctx.rng.shuffle(&mut v);
    let mut all = Vec::with_capacity(n);
    for (i, s) in io.into_iter().enumerate() {
        if i % gap == 0 {
            all.extend(v.pop());
        }
        all.push(s);
    }
    all.extend(v);
    let vs = variants(ctx, vec![package], all);
    let drawing = ctx.flip(0.4);
    let g = if ctx.flip(0.75) {
        by_bank(ctx, &vs, drawing)
    } else {
        pin_groups(ctx, &vs, drawing, false)
    };
    let rows = ic_rows(ctx);
    whole(ctx, "ic", TITLES[usize::from(!large)], vs, rows, g)
}
