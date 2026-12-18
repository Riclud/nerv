//! The engine's module hooks, handing every question to the runtime's `Modules`.

use std::rc::Rc;

use nerv_engine::Modules;
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::Declared;
use rquickjs::{Ctx, Error, Module, Result, WriteOptions};

pub struct HostResolver(Rc<dyn Modules>);

impl HostResolver {
    pub fn new(modules: Rc<dyn Modules>) -> Self {
        Self(modules)
    }
}

impl Resolver for HostResolver {
    fn resolve<'js>(
        &mut self,
        _ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> Result<String> {
        // The door to the runtime belongs to the engine, so the engine loads it.
        let engine_owned = [
            crate::ops::MODULE,
            crate::globals::MODULE,
            crate::console::INSPECT_MODULE,
            crate::control::MODULE,
            crate::timers::MODULE,
            crate::script::MODULE,
        ];

        // The runtime still decides who may import them.
        let resolved = self
            .0
            .resolve(base, name)
            .map_err(|message| Error::new_resolving_message(base, name, message))?;

        if engine_owned.contains(&name) {
            return Ok(name.to_string());
        }

        Ok(resolved)
    }
}

pub struct HostLoader(Rc<dyn Modules>);

impl HostLoader {
    pub fn new(modules: Rc<dyn Modules>) -> Self {
        Self(modules)
    }
}

impl Loader for HostLoader {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        attributes: Option<ImportAttributes<'js>>,
    ) -> Result<Module<'js, Declared>> {
        // `with { type: "text" }` is Bun's: the file's text is the default export.
        if attributes.is_some_and(|attributes| {
            attributes.get_type().ok().flatten().as_deref() == Some("text")
        }) {
            let text = std::fs::read_to_string(name).map_err(|err| {
                Error::new_loading_message(name, format!("cannot read {name}: {err}"))
            })?;
            let text = rquickjs::String::from_str(ctx.clone(), &text)?;
            let quoted: String = ctx
                .json_stringify(text)?
                .map_or(Ok(String::new()), |text| text.to_string())?;

            return declare(ctx, name, format!("export default {quoted};\n"), false);
        }

        if name == crate::ops::MODULE {
            return Module::declare_def::<crate::ops::OpsModule, _>(ctx.clone(), name);
        }

        if name == crate::globals::MODULE {
            return Module::declare_def::<crate::globals::GlobalsModule, _>(ctx.clone(), name);
        }

        if name == crate::console::INSPECT_MODULE {
            return Module::declare_def::<crate::console::InspectModule, _>(ctx.clone(), name);
        }

        if name == crate::control::MODULE {
            return Module::declare_def::<crate::control::ControlModule, _>(ctx.clone(), name);
        }

        if name == crate::timers::MODULE {
            return Module::declare_def::<crate::timers::TimersModule, _>(ctx.clone(), name);
        }

        if name == crate::script::MODULE {
            return Module::declare_def::<crate::script::ScriptModule, _>(ctx.clone(), name);
        }

        let code = self
            .0
            .load(name)
            .map_err(|message| Error::new_loading_message(name, message))?;

        // The runtime's own modules — built-ins and compiled sources — are
        // parsed at every boot otherwise; the bytecode cache takes them out
        // of the way once compiled, the same files script.rs keeps for
        // CommonJS. The cache key carries the source, so an upgraded nerv
        // reads nothing stale.
        if let Some(bytecode) = self.0.bytecode(name, &code)
            && let Ok(module) = unsafe { Module::load(ctx.clone(), &bytecode) }
        {
            return declare_meta(ctx, module, name, false);
        }

        let module = declare(ctx, name, code.clone(), false)?;

        if let Ok(bytecode) = module.write(WriteOptions::default()) {
            self.0.keep_bytecode(name, &code, &bytecode);
        }

        Ok(module)
    }
}

/// Declares a module with its `import.meta`: `url` (a file:// URL for files) and `main`,
/// true only for the module nerv was asked to run; a file also has its `filename` and
/// `dirname` (and Bun's `path`, `dir` and `file`).
pub fn declare<'js>(
    ctx: &Ctx<'js>,
    name: &str,
    code: String,
    main: bool,
) -> Result<Module<'js, Declared>> {
    let module = Module::declare(ctx.clone(), name, code)?;

    declare_meta(ctx, module, name, main)
}

/// The `import.meta` of a module: `url` (a file:// URL for files) and `main`,
/// true only for the module nerv was asked to run; a file also has its
/// `filename` and `dirname` (and Bun's `path`, `dir` and `file`).
pub(crate) fn declare_meta<'js>(
    ctx: &Ctx<'js>,
    module: Module<'js, Declared>,
    name: &str,
    main: bool,
) -> Result<Module<'js, Declared>> {
    let meta = module.meta()?;

    meta.set("url", url_of(name))?;
    meta.set("main", main)?;

    // A file's path and folder, by Node's names and by Bun's.
    if let Some((dir, file)) = name.strip_prefix('/').and_then(|_| name.rsplit_once('/')) {
        let dir = if dir.is_empty() { "/" } else { dir };

        meta.set("filename", name)?;
        meta.set("dirname", dir)?;
        meta.set("path", name)?;
        meta.set("dir", dir)?;
        meta.set("file", file)?;
    }

    Ok(module)
}

fn url_of(name: &str) -> String {
    if !name.starts_with('/') {
        return name.to_string();
    }

    let mut url = String::from("file://");

    for byte in name.bytes() {
        let plain = byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte);

        if plain {
            url.push(byte as char);
            continue;
        }

        url.push_str(&format!("%{byte:02X}"));
    }

    url
}
