// SPDX-License-Identifier: GPL-3.0-only
//! Writes `classes.dex` from the declarations in `droiddesk-glue`.
//!
//! Format: <https://source.android.com/docs/core/runtime/dex-format>, version 035. Only the
//! handful of instructions the glue needs are produced.
use droiddesk_glue::{Body, Class, Method, Super, PROTECTED, PUBLIC, STATIC};
use std::collections::{BTreeMap, BTreeSet};

const NO_INDEX: u32 = 0xffff_ffff;
const ACC_NATIVE: u32 = 0x100;
const ACC_CONSTRUCTOR: u32 = 0x1_0000;
const ACC_FINAL: u32 = 0x10;

type Proto = (String, Vec<String>);
/// Class, name, prototype.
type MethodKey = (String, String, Proto);
/// Class, name, type.
type FieldKey = (String, String, String);

fn descriptor(class: &str) -> String {
    format!("L{class};")
}

/// `(ILjava/lang/String;)V` to return type and parameters.
fn parse_sig(sig: &str) -> Proto {
    let (args, ret) = sig
        .strip_prefix('(')
        .and_then(|s| s.split_once(')'))
        .unwrap_or_else(|| panic!("bad signature {sig}"));
    let mut params = vec![];
    let mut rest = args;
    while !rest.is_empty() {
        let base = rest.trim_start_matches('[');
        let dims = rest.len() - base.len();
        let len = if base.starts_with('L') {
            base.find(';')
                .unwrap_or_else(|| panic!("bad signature {sig}"))
                + 1
        } else {
            1
        };
        params.push(rest[..dims + len].to_owned());
        rest = &rest[dims + len..];
    }
    (ret.to_owned(), params)
}

/// Registers an argument list occupies.
fn words(params: &[String]) -> u16 {
    params
        .iter()
        .map(|p| if p == "J" || p == "D" { 2 } else { 1 })
        .sum()
}

fn shorty(p: &Proto) -> String {
    let c = |t: &str| {
        if t.starts_with(['L', '[']) {
            'L'
        } else {
            t.chars().next().unwrap_or('V')
        }
    };
    std::iter::once(c(&p.0))
        .chain(p.1.iter().map(|t| c(t)))
        .collect()
}

/// Everything the file refers to. Indices follow from the order the format prescribes.
#[derive(Default)]
struct Pool {
    strings: BTreeSet<String>,
    types: BTreeSet<String>,
    protos: BTreeSet<Proto>,
    fields: BTreeSet<FieldKey>,
    methods: BTreeSet<MethodKey>,
}

impl Pool {
    fn ty(&mut self, t: &str) {
        self.strings.insert(t.to_owned());
        self.types.insert(t.to_owned());
    }
    fn proto(&mut self, p: &Proto) {
        self.strings.insert(shorty(p));
        self.ty(&p.0);
        for t in &p.1 {
            self.ty(t);
        }
        self.protos.insert(p.clone());
    }
    fn method(&mut self, m: &MethodKey) {
        self.ty(&m.0);
        self.strings.insert(m.1.clone());
        self.proto(&m.2);
        self.methods.insert(m.clone());
    }
    fn field(&mut self, f: &FieldKey) {
        self.ty(&f.0);
        self.strings.insert(f.1.clone());
        self.ty(&f.2);
        self.fields.insert(f.clone());
    }
}

/// Final numbering. All names are ASCII, so byte order equals the required UTF-16 order, and
/// the order of the sets equals the order by index.
struct Index {
    strings: BTreeMap<String, u32>,
    types: BTreeMap<String, u32>,
    protos: BTreeMap<Proto, u32>,
    fields: BTreeMap<FieldKey, u32>,
    methods: BTreeMap<MethodKey, u32>,
}

fn number<T: Ord + Clone>(set: &BTreeSet<T>) -> BTreeMap<T, u32> {
    set.iter().cloned().zip(0..).collect()
}

/// A method body before indices are known.
struct Code {
    registers: u16,
    ins: u16,
    outs: u16,
    ops: Vec<Op>,
}

enum Op {
    /// `invoke-direct` or `invoke-static` with registers and target.
    Invoke {
        stat: bool,
        args: Vec<u8>,
        method: MethodKey,
    },
    /// Stores `value` in a field of `object`.
    Put {
        value: u8,
        object: u8,
        field: FieldKey,
    },
    Const {
        register: u8,
        value: i32,
    },
    ConstString {
        register: u8,
        text: String,
    },
    New {
        register: u8,
        class: String,
    },
    StaticPut {
        register: u8,
        field: FieldKey,
    },
    StaticGet {
        register: u8,
        field: FieldKey,
    },
    ReturnVoid,
    ReturnObject(u8),
    Return(u8),
}

impl Op {
    fn collect(&self, p: &mut Pool) {
        match self {
            Op::Invoke { method, .. } => p.method(method),
            Op::Put { field, .. } | Op::StaticPut { field, .. } | Op::StaticGet { field, .. } => {
                p.field(field)
            }
            Op::ConstString { text, .. } => drop(p.strings.insert(text.clone())),
            Op::New { class, .. } => p.ty(&descriptor(class)),
            _ => {}
        }
    }

    fn encode(&self, ix: &Index, out: &mut Vec<u16>) {
        let idx = |i: u32| u16::try_from(i).expect("small file");
        match self {
            Op::Invoke { stat, args, method } => {
                assert!(args.len() <= 4);
                let op: u16 = if *stat { 0x71 } else { 0x70 };
                out.push(op | (args.len() as u16) << 12);
                out.push(idx(ix.methods[method]));
                out.push(
                    args.iter()
                        .enumerate()
                        .map(|(i, r)| u16::from(*r) << (4 * i))
                        .sum(),
                );
            }
            Op::Put {
                value,
                object,
                field,
            } => {
                let op: u16 = match field.2.as_str() {
                    "J" => 0x5a,
                    "I" => 0x59,
                    t => panic!("field type {t}"),
                };
                out.push(op | u16::from(*value) << 8 | u16::from(*object) << 12);
                out.push(idx(ix.fields[field]));
            }
            Op::Const { register, value } => {
                out.push(0x14 | u16::from(*register) << 8);
                out.push(*value as u32 as u16);
                out.push((*value as u32 >> 16) as u16);
            }
            Op::ConstString { register, text } => {
                out.push(0x1a | u16::from(*register) << 8);
                out.push(idx(ix.strings[text]));
            }
            Op::New { register, class } => {
                out.push(0x22 | u16::from(*register) << 8);
                out.push(idx(ix.types[&descriptor(class)]));
            }
            Op::StaticPut { register, field } => {
                out.push(0x69 | u16::from(*register) << 8);
                out.push(idx(ix.fields[field]));
            }
            Op::StaticGet { register, field } => {
                out.push(0x62 | u16::from(*register) << 8);
                out.push(idx(ix.fields[field]));
            }
            Op::ReturnVoid => out.push(0x0e),
            Op::Return(r) => out.push(0x0f | u16::from(*r) << 8),
            Op::ReturnObject(r) => out.push(0x11 | u16::from(*r) << 8),
        }
    }
}

fn instance(c: &Class) -> FieldKey {
    (descriptor(c.name), "instance".into(), descriptor(c.name))
}

fn body(c: &Class, m: &Method) -> Option<Code> {
    let proto = parse_sig(m.sig);
    let ins = words(&proto.1) + u16::from(m.access & STATIC == 0);
    let super_init = |sig: &str| (descriptor(c.parent), "<init>".to_owned(), parse_sig(sig));
    let put = |value: u8, object: u8| {
        let (name, ty) = c.field.unwrap_or_else(|| panic!("{} has no field", c.name));
        Op::Put {
            value,
            object,
            field: (descriptor(c.name), name.into(), ty.into()),
        }
    };
    Some(match m.body {
        Body::Native | Body::Xlorie => return None,
        Body::Zero => {
            // Arguments sit in the highest registers; v0 is free.
            let mut ops = vec![];
            match proto.0.as_str() {
                "V" => ops.push(Op::ReturnVoid),
                t => {
                    ops.push(Op::Const {
                        register: 0,
                        value: 0,
                    });
                    ops.push(if t.starts_with(['L', '[']) {
                        Op::ReturnObject(0)
                    } else {
                        Op::Return(0)
                    });
                }
            }
            Code {
                registers: ins + 1,
                ins,
                outs: 0,
                ops,
            }
        }
        Body::Instance => Code {
            registers: 1,
            ins: 0,
            outs: 0,
            ops: vec![
                Op::StaticGet {
                    register: 0,
                    field: instance(c),
                },
                Op::ReturnObject(0),
            ],
        },
        Body::Construct(how) => {
            let p = &proto.1;
            let (registers, outs, mut ops) = match how {
                Super::Nothing => {
                    let mut ops = vec![Op::Invoke {
                        stat: false,
                        args: vec![0],
                        method: super_init("()V"),
                    }];
                    if !p.is_empty() {
                        ops.push(put(1, 0));
                    }
                    (ins, 1, ops)
                }
                Super::First => {
                    let mut ops = vec![Op::Invoke {
                        stat: false,
                        args: vec![0, 1],
                        method: super_init(&format!("({})V", p[0])),
                    }];
                    if p.len() > 1 {
                        ops.push(put(2, 0));
                    }
                    (ins, 2, ops)
                }
                Super::FirstAnd(value) => {
                    let init = Op::Invoke {
                        stat: false,
                        args: vec![1, 2, 0],
                        method: super_init(&format!("({}I)V", p[0])),
                    };
                    (ins + 1, 3, vec![Op::Const { register: 0, value }, init])
                }
                Super::Both => (
                    ins,
                    3,
                    vec![Op::Invoke {
                        stat: false,
                        args: vec![0, 1, 2],
                        method: super_init(m.sig),
                    }],
                ),
            };
            ops.push(Op::ReturnVoid);
            Code {
                registers,
                ins,
                outs,
                ops,
            }
        }
    })
}

fn static_init(c: &Class) -> Option<Code> {
    let mut ops = vec![];
    if let Some(lib) = c.library {
        ops.push(Op::ConstString {
            register: 0,
            text: lib.into(),
        });
        let load = (
            descriptor("java/lang/System"),
            "loadLibrary".to_owned(),
            parse_sig("(Ljava/lang/String;)V"),
        );
        ops.push(Op::Invoke {
            stat: true,
            args: vec![0],
            method: load,
        });
    }
    if c.singleton {
        ops.push(Op::New {
            register: 0,
            class: c.name.into(),
        });
        ops.push(Op::Invoke {
            stat: false,
            args: vec![0],
            method: (descriptor(c.name), "<init>".into(), parse_sig("()V")),
        });
        ops.push(Op::StaticPut {
            register: 0,
            field: instance(c),
        });
    }
    if ops.is_empty() {
        return None;
    }
    ops.push(Op::ReturnVoid);
    Some(Code {
        registers: 1,
        ins: 0,
        outs: 1,
        ops,
    })
}

fn uleb(out: &mut Vec<u8>, mut v: u32) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            return out.push(b);
        }
        out.push(b | 0x80);
    }
}

fn u32s(out: &mut Vec<u8>, values: &[u32]) {
    values.iter().for_each(|v| out.extend(v.to_le_bytes()));
}
fn u16s(out: &mut Vec<u8>, values: &[u16]) {
    values.iter().for_each(|v| out.extend(v.to_le_bytes()));
}
fn align4(out: &mut Vec<u8>) {
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

pub fn build(classes: &[Class]) -> Vec<u8> {
    // 1. Collect every method with its body, and everything it mentions.
    let mut pool = Pool::default();
    let mut bodies: Vec<BTreeMap<MethodKey, (u32, Option<Code>)>> = vec![];
    for c in classes {
        pool.ty(&descriptor(c.name));
        pool.ty(&descriptor(c.parent));
        c.interfaces.iter().for_each(|i| pool.ty(&descriptor(i)));
        if let Some((name, ty)) = c.field {
            pool.field(&(descriptor(c.name), name.into(), ty.into()));
        }
        if c.singleton {
            pool.field(&instance(c));
        }
        let mut list = BTreeMap::new();
        for m in c.methods {
            let mut access = m.access;
            debug_assert!(access & (PUBLIC | PROTECTED) != 0);
            access |= match m.body {
                Body::Native | Body::Xlorie => ACC_NATIVE,
                Body::Construct(_) => ACC_CONSTRUCTOR,
                _ => 0,
            };
            let key = (descriptor(c.name), m.name.to_owned(), parse_sig(m.sig));
            assert!(
                list.insert(key, (access, body(c, m))).is_none(),
                "{}.{} declared twice",
                c.name,
                m.name
            );
        }
        if let Some(code) = static_init(c) {
            list.insert(
                (descriptor(c.name), "<clinit>".into(), parse_sig("()V")),
                (STATIC | ACC_CONSTRUCTOR, Some(code)),
            );
        }
        for (key, (_, code)) in &list {
            pool.method(key);
            code.iter()
                .flat_map(|c| &c.ops)
                .for_each(|op| op.collect(&mut pool));
        }
        bodies.push(list);
    }
    let ix = Index {
        strings: number(&pool.strings),
        types: number(&pool.types),
        protos: number(&pool.protos),
        fields: number(&pool.fields),
        methods: number(&pool.methods),
    };

    // 2. Lay out the fixed-size tables; the data section follows them.
    const HEADER: usize = 0x70;
    let off_strings = HEADER;
    let off_types = off_strings + 4 * ix.strings.len();
    let off_protos = off_types + 4 * ix.types.len();
    let off_fields = off_protos + 12 * ix.protos.len();
    let off_methods = off_fields + 8 * ix.fields.len();
    let off_classes = off_methods + 8 * ix.methods.len();
    let off_data = off_classes + 32 * classes.len();
    let mut data: Vec<u8> = vec![];
    let at = |data: &Vec<u8>| (off_data + data.len()) as u32;
    // Kind, count, offset.
    let mut map: Vec<(u16, usize, u32)> = vec![(0x0000, 1, 0)];
    for (kind, len, off) in [
        (0x0001, ix.strings.len(), off_strings),
        (0x0002, ix.types.len(), off_types),
        (0x0003, ix.protos.len(), off_protos),
        (0x0004, ix.fields.len(), off_fields),
        (0x0005, ix.methods.len(), off_methods),
        (0x0006, classes.len(), off_classes),
    ] {
        map.push((kind, len, off as u32));
    }

    // Type lists: interfaces and parameters.
    let mut lists: BTreeMap<Vec<u32>, u32> = BTreeMap::new();
    let types_of = |list: &[String]| -> Vec<u32> { list.iter().map(|t| ix.types[t]).collect() };
    let interfaces: Vec<Vec<u32>> = classes
        .iter()
        .map(|c| {
            types_of(
                &c.interfaces
                    .iter()
                    .map(|i| descriptor(i))
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    for p in ix.protos.keys() {
        lists.insert(types_of(&p.1), 0);
    }
    for i in &interfaces {
        lists.insert(i.clone(), 0);
    }
    lists.remove(&vec![]);
    map.push((0x1001, lists.len(), at(&data)));
    for (list, offset) in &mut lists {
        align4(&mut data);
        *offset = at(&data);
        u32s(&mut data, &[list.len() as u32]);
        u16s(
            &mut data,
            &list.iter().map(|t| *t as u16).collect::<Vec<_>>(),
        );
    }
    align4(&mut data);
    let list_offset = |l: &Vec<u32>| lists.get(l).copied().unwrap_or(0);

    // Code.
    let code_count = bodies
        .iter()
        .flat_map(|b| b.values())
        .filter(|(_, c)| c.is_some())
        .count();
    map.push((0x2001, code_count, at(&data)));
    let mut code_offsets: BTreeMap<&MethodKey, u32> = BTreeMap::new();
    for (key, (_, code)) in bodies.iter().flatten() {
        let Some(code) = code else { continue };
        align4(&mut data);
        code_offsets.insert(key, at(&data));
        let mut insns = vec![];
        code.ops.iter().for_each(|op| op.encode(&ix, &mut insns));
        u16s(&mut data, &[code.registers, code.ins, code.outs, 0]);
        u32s(&mut data, &[0, insns.len() as u32]);
        u16s(&mut data, &insns);
    }

    // Strings.
    map.push((0x2002, ix.strings.len(), at(&data)));
    let mut string_offsets = vec![];
    for s in ix.strings.keys() {
        assert!(s.is_ascii() && !s.contains('\0'));
        string_offsets.push(at(&data));
        uleb(&mut data, s.len() as u32);
        data.extend(s.as_bytes());
        data.push(0);
    }

    // Class data.
    map.push((0x2000, classes.len(), at(&data)));
    let mut class_offsets = vec![];
    for (c, list) in classes.iter().zip(&bodies) {
        class_offsets.push(at(&data));
        let is_direct = |k: &MethodKey, access: u32| {
            access & (STATIC | ACC_CONSTRUCTOR) != 0 || k.1.starts_with('<')
        };
        let (direct, virt): (Vec<_>, Vec<_>) = list
            .iter()
            .partition(|(k, (access, _))| is_direct(k, *access));
        uleb(&mut data, u32::from(c.singleton));
        uleb(&mut data, u32::from(c.field.is_some()));
        uleb(&mut data, direct.len() as u32);
        uleb(&mut data, virt.len() as u32);
        if c.singleton {
            uleb(&mut data, ix.fields[&instance(c)]);
            uleb(&mut data, STATIC | ACC_FINAL);
        }
        if let Some((name, ty)) = c.field {
            uleb(
                &mut data,
                ix.fields[&(descriptor(c.name), name.into(), ty.into())],
            );
            uleb(&mut data, PUBLIC);
        }
        for group in [direct, virt] {
            let mut last = 0;
            for (key, (access, _)) in group {
                let i = ix.methods[key];
                uleb(&mut data, i - last);
                last = i;
                uleb(&mut data, *access);
                uleb(&mut data, code_offsets.get(key).copied().unwrap_or(0));
            }
        }
    }
    align4(&mut data);
    let map_offset = at(&data);
    map.push((0x1000, 1, map_offset));
    u32s(&mut data, &[map.len() as u32]);
    for (kind, len, off) in &map {
        u16s(&mut data, &[*kind, 0]);
        u32s(&mut data, &[*len as u32, *off]);
    }

    // 3. Header and tables.
    let total = off_data + data.len();
    let mut out = b"dex\n035\0".to_vec();
    out.extend([0u8; 24]); // checksum and signature, below
    u32s(
        &mut out,
        &[total as u32, HEADER as u32, 0x1234_5678, 0, 0, map_offset],
    );
    for (len, off) in [
        (ix.strings.len(), off_strings),
        (ix.types.len(), off_types),
        (ix.protos.len(), off_protos),
        (ix.fields.len(), off_fields),
        (ix.methods.len(), off_methods),
        (classes.len(), off_classes),
        (data.len(), off_data),
    ] {
        u32s(&mut out, &[len as u32, off as u32]);
    }
    assert_eq!(out.len(), HEADER);
    u32s(&mut out, &string_offsets);
    ix.types
        .keys()
        .for_each(|t| u32s(&mut out, &[ix.strings[t]]));
    for p in ix.protos.keys() {
        u32s(
            &mut out,
            &[
                ix.strings[&shorty(p)],
                ix.types[&p.0],
                list_offset(&types_of(&p.1)),
            ],
        );
    }
    for (class, name, ty) in ix.fields.keys() {
        u16s(&mut out, &[ix.types[class] as u16, ix.types[ty] as u16]);
        u32s(&mut out, &[ix.strings[name]]);
    }
    for (class, name, proto) in ix.methods.keys() {
        u16s(&mut out, &[ix.types[class] as u16, ix.protos[proto] as u16]);
        u32s(&mut out, &[ix.strings[name]]);
    }
    for ((c, list), offset) in classes.iter().zip(&interfaces).zip(&class_offsets) {
        u32s(
            &mut out,
            &[
                ix.types[&descriptor(c.name)],
                PUBLIC,
                ix.types[&descriptor(c.parent)],
                list_offset(list),
                NO_INDEX,
                0,
                *offset,
                0,
            ],
        );
    }
    assert_eq!(out.len(), off_data);
    out.extend(data);

    use sha1::{Digest, Sha1};
    let signature = Sha1::digest(&out[32..]);
    out[12..32].copy_from_slice(&signature);
    let sum = adler32(&out[12..]);
    out[8..12].copy_from_slice(&sum.to_le_bytes());
    out
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for x in chunk {
            a += u32::from(*x);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    b << 16 | a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures() {
        assert_eq!(
            parse_sig("(I[Ljava/lang/String;J)V"),
            (
                "V".into(),
                vec!["I".into(), "[Ljava/lang/String;".into(), "J".into()]
            )
        );
        assert_eq!(shorty(&parse_sig("([BLa/B;Z)Lx/Y;")), "LLLZ");
        assert_eq!(words(&parse_sig("(JI)V").1), 3);
    }

    #[test]
    fn checksums_and_sizes() {
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
        let dex = build(droiddesk_glue::CLASSES);
        assert_eq!(&dex[..8], b"dex\n035\0");
        assert_eq!(
            u32::from_le_bytes(dex[32..36].try_into().unwrap()) as usize,
            dex.len()
        );
        assert_eq!(
            u32::from_le_bytes(dex[8..12].try_into().unwrap()),
            adler32(&dex[12..])
        );
    }

    /// ART requires that a class follows its superclass when both are in the file.
    #[test]
    fn superclasses_come_first() {
        let classes = droiddesk_glue::CLASSES;
        for (i, c) in classes.iter().enumerate() {
            if let Some(p) = classes.iter().position(|o| o.name == c.parent) {
                assert!(p < i, "{} before {}", c.parent, c.name);
            }
        }
    }

    /// `droiddesk-android` cannot be compiled on a PC, so compare its table as text.
    #[test]
    fn every_native_method_is_implemented() {
        let source = include_str!("../../crates/android/src/entry.rs");
        for m in droiddesk_glue::CLASSES
            .iter()
            .flat_map(|c| c.methods)
            .filter(|m| m.body == Body::Native)
        {
            assert!(
                source.contains(&format!("\"{}\" \"{}\"", m.name, m.sig)),
                "{} {}",
                m.name,
                m.sig
            );
        }
    }
}
