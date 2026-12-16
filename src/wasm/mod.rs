//! Emit a self-contained wasm32 module. Only output requires a WASI import.

mod code;
mod runtime;

use crate::{
    ir::{Inst, Op, Program},
    types::Ty,
};
use runtime::{Helper, MAX_PAGES};
use std::collections::{BTreeMap, BTreeSet};
use wasm_encoder::*;

const WORD: MemArg = MemArg {
    offset: 0,
    align: 2,
    memory_index: 0,
};
const BYTE: MemArg = MemArg { align: 0, ..WORD };
const STATIC_START: i32 = 32;

#[derive(Default)]
struct Layout {
    data: Vec<u8>,
    literals: BTreeMap<String, i32>,
    helpers: BTreeMap<Helper, u32>,
    first_user: u32,
    indirect: bool,
}

impl Layout {
    fn new(program: &Program) -> Self {
        let mut layout = Self::default();
        let mut needed = BTreeSet::from([Helper::Alloc]);
        for func in &program.functions {
            layout.scan(&func.body, &mut needed);
        }
        if needed.contains(&Helper::StrIndex) {
            needed.insert(Helper::Scalar);
        }
        if needed.contains(&Helper::StrLength) || needed.contains(&Helper::Scalar) {
            needed.insert(Helper::Width);
        }
        // Function index zero is reserved for fd_write when present.
        let mut index = u32::from(needed.contains(&Helper::Write));
        for helper in needed {
            layout.helpers.insert(helper, index);
            index += 1;
        }
        layout.first_user = index;
        layout
    }

    fn scan(&mut self, code: &[Inst], needed: &mut BTreeSet<Helper>) {
        for inst in code {
            let helper = match inst {
                Inst::If(_, yes, no) => {
                    self.scan(yes, needed);
                    self.scan(no, needed);
                    continue;
                }
                Inst::Loop(body) => {
                    self.scan(body, needed);
                    continue;
                }
                Inst::Write(_) => Helper::Write,
                Inst::Push(..) => Helper::Push,
                Inst::Set(_, op) => match op {
                    Op::Invoke(..) => {
                        self.indirect = true;
                        continue;
                    }
                    Op::Str(s) => {
                        if !self.literals.contains_key(s) {
                            self.literals.insert(s.clone(), self.heap_base());
                            self.data.extend((s.len() as u32).to_le_bytes());
                            self.data.extend_from_slice(s.as_bytes());
                            self.data.resize(self.data.len().next_multiple_of(4), 0);
                        }
                        continue;
                    }
                    Op::ListWithCapacity(_) => Helper::List,
                    Op::Index(..) => Helper::Index,
                    Op::StrEqual(..) => Helper::Equal,
                    Op::StrLength(_) => Helper::StrLength,
                    Op::StrIndex(..) => Helper::StrIndex,
                    Op::ReadScalar(..) => Helper::Scalar,
                    Op::IntToStr(_) => Helper::ToStr,
                    Op::Concat(..) => Helper::Concat,
                    _ => continue,
                },
                _ => continue,
            };
            needed.insert(helper);
        }
    }

    fn heap_base(&self) -> i32 {
        STATIC_START + self.data.len() as i32
    }
    fn user(&self, id: usize) -> u32 {
        self.first_user + id as u32
    }
}

#[derive(Default)]
struct Types {
    section: TypeSection,
    ids: BTreeMap<(usize, bool), u32>,
}

impl Types {
    fn id(&mut self, inputs: usize, returns: bool) -> u32 {
        *self.ids.entry((inputs, returns)).or_insert_with(|| {
            let id = self.section.len();
            self.section
                .ty()
                .function(vec![ValType::I32; inputs], returns.then_some(ValType::I32));
            id
        })
    }
}

#[derive(Default)]
struct ModuleBuilder {
    types: Types,
    functions: FunctionSection,
    imports: ImportSection,
    exports: ExportSection,
    names: NameMap,
    code: CodeSection,
}

impl ModuleBuilder {
    fn add(&mut self, name: &str, arity: usize, returns: bool, body: Function) -> u32 {
        let index = self.imports.len() + self.functions.len();
        self.names.append(index, name);
        self.functions.function(self.types.id(arity, returns));
        self.code.function(&body);
        index
    }

    fn wrapper(&mut self, name: &str, target: u32, params: &[Ty], returns: bool) {
        let mut body = Function::new([]);
        let mut w = body.instructions();
        w.i32_const(0); // Empty closure environment for a package function.
        for (i, ty) in params.iter().enumerate() {
            w.local_get(i as u32);
            if *ty == Ty::Bool {
                w.i32_eqz().i32_eqz();
            }
        }
        w.call(target);
        if !returns {
            w.drop();
        }
        w.end();
        let index = self.add(name, params.len(), returns, body);
        self.exports.export(name, ExportKind::Func, index);
    }
}

pub fn emit(program: &Program) -> Vec<u8> {
    let layout = Layout::new(program);
    let mut b = ModuleBuilder::default();
    if layout.helpers.contains_key(&Helper::Write) {
        b.imports.import(
            "wasi_snapshot_preview1",
            "fd_write",
            EntityType::Function(b.types.id(4, true)),
        );
        b.names.append(0, "fd_write");
    }
    for (&helper, &id) in &layout.helpers {
        let index = b.add(
            &format!("goo::{helper:?}"),
            helper.arity(),
            helper.returns(),
            helper.body(&layout.helpers),
        );
        debug_assert_eq!(index, id);
    }
    for (id, func) in program.functions.iter().enumerate() {
        let body = code::function(func, &layout, &mut b.types);
        let index = b.add(&func.name, func.params.len() + 1, true, body);
        debug_assert_eq!(index, layout.user(id));
    }
    for (id, func) in program.functions.iter().enumerate() {
        if func.public || Some(id) == program.entry {
            b.wrapper(
                &func.name,
                layout.user(id),
                &func.params,
                func.result != Ty::Unit,
            );
        }
    }
    if let Some(entry) = program.entry {
        b.wrapper("_start", layout.user(entry), &[], false);
    }
    let heap = layout.heap_base();
    let mut reset = Function::new([]);
    reset.instructions().i32_const(heap).global_set(0).end();
    let reset_index = b.add("goo_reset", 0, false, reset);
    b.exports.export("goo_reset", ExportKind::Func, reset_index);
    b.exports.export(
        "goo_alloc",
        ExportKind::Func,
        layout.helpers[&Helper::Alloc],
    );
    b.exports.export("memory", ExportKind::Memory, 0);

    let mut module = Module::new();
    module.section(&b.types.section);
    if !b.imports.is_empty() {
        module.section(&b.imports);
    }
    module.section(&b.functions);
    let mut elements = ElementSection::new();
    if layout.indirect {
        let len = program.functions.len() as u64;
        let mut tables = TableSection::new();
        tables.table(TableType {
            element_type: RefType::FUNCREF,
            minimum: len,
            maximum: Some(len),
            table64: false,
            shared: false,
        });
        module.section(&tables);
        let ids: Vec<_> = (0..program.functions.len())
            .map(|i| layout.user(i))
            .collect();
        elements.active(
            None,
            &ConstExpr::i32_const(0),
            Elements::Functions(ids.into()),
        );
    }
    let mut memory = MemorySection::new();
    memory.memory(MemoryType {
        minimum: (heap as u64).div_ceil(65536),
        maximum: Some(MAX_PAGES),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    let mut globals = GlobalSection::new();
    globals.global(
        GlobalType {
            val_type: ValType::I32,
            mutable: true,
            shared: false,
        },
        &ConstExpr::i32_const(heap),
    );
    module
        .section(&memory)
        .section(&globals)
        .section(&b.exports);
    if layout.indirect {
        module.section(&elements);
    }
    module.section(&b.code);
    if !layout.data.is_empty() {
        let mut data = DataSection::new();
        data.active(0, &ConstExpr::i32_const(STATIC_START), layout.data);
        module.section(&data);
    }
    let mut names = NameSection::new();
    names.functions(&b.names);
    module.section(&names);
    module.finish()
}
