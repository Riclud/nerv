//! The engine's module hooks, handing every question to the runtime's `Modules`.

use std::rc::Rc;

use nerv_engine::Modules;
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::Declared;
use rquickjs::{Ctx, Error, Module, Result};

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
        self.0
            .resolve(base, name)
            .map_err(|message| Error::new_resolving_message(base, name, message))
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
        _attributes: Option<ImportAttributes<'js>>,
    ) -> Result<Module<'js, Declared>> {
        let code = self
            .0
            .load(name)
            .map_err(|message| Error::new_loading_message(name, message))?;

        Module::declare(ctx.clone(), name, code)
    }
}
