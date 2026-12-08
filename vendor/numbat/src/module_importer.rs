use std::path::PathBuf;

use crate::resolver::ModulePath;

pub trait ModuleImporter: Send + Sync {
    fn import(&self, path: &ModulePath) -> Option<(String, Option<PathBuf>)>;
    fn list_modules(&self) -> Vec<ModulePath>;
}

#[derive(Debug, Clone, Default)]
pub struct NullImporter {}

impl ModuleImporter for NullImporter {
    fn import(&self, _: &ModulePath) -> Option<(String, Option<PathBuf>)> {
        None
    }

    fn list_modules(&self) -> Vec<ModulePath> {
        vec![]
    }
}

/// Imports the trimmed set of built-in modules compiled into this crate.
#[derive(Debug, Clone, Default)]
pub struct BuiltinModuleImporter {}

impl ModuleImporter for BuiltinModuleImporter {
    fn import(&self, module_path: &ModulePath) -> Option<(String, Option<PathBuf>)> {
        let parts: Vec<&str> = module_path.0.iter().map(|part| part.as_str()).collect();
        let code = match parts.as_slice() {
            ["prelude"] => include_str!("../modules/prelude.nbt"),
            ["core", "scalar"] => include_str!("../modules/core/scalar.nbt"),
            ["core", "dimensions"] => include_str!("../modules/core/dimensions.nbt"),
            ["core", "functions"] => include_str!("../modules/core/functions.nbt"),
            ["math", "constants"] => include_str!("../modules/math/constants.nbt"),
            ["math", "transcendental"] => include_str!("../modules/math/transcendental.nbt"),
            ["math", "trigonometry"] => include_str!("../modules/math/trigonometry.nbt"),
            ["units", "si"] => include_str!("../modules/units/si.nbt"),
            ["units", "misc"] => include_str!("../modules/units/misc.nbt"),
            ["units", "imperial"] => include_str!("../modules/units/imperial.nbt"),
            ["units", "us_customary"] => include_str!("../modules/units/us_customary.nbt"),
            ["units", "astronomical"] => include_str!("../modules/units/astronomical.nbt"),
            ["units", "bit"] => include_str!("../modules/units/bit.nbt"),
            ["units", "partsperx"] => include_str!("../modules/units/partsperx.nbt"),
            _ => return None,
        };

        let mut path = PathBuf::from("<builtin>").join("modules");
        for part in &parts {
            path.push(part);
        }
        path.set_extension("nbt");

        Some((code.to_owned(), Some(path)))
    }

    fn list_modules(&self) -> Vec<ModulePath> {
        vec![]
    }
}

pub struct ChainedImporter {
    main: Box<dyn ModuleImporter>,
    fallback: Box<dyn ModuleImporter>,
}

impl ChainedImporter {
    pub fn new(main: Box<dyn ModuleImporter>, fallback: Box<dyn ModuleImporter>) -> Self {
        Self { main, fallback }
    }
}

impl ModuleImporter for ChainedImporter {
    fn import(&self, path: &ModulePath) -> Option<(String, Option<PathBuf>)> {
        if let result @ Some(_) = self.main.import(path) {
            result
        } else {
            self.fallback.import(path)
        }
    }

    fn list_modules(&self) -> Vec<ModulePath> {
        let mut modules = self.main.list_modules();
        modules.extend(self.fallback.list_modules());

        modules.sort();
        modules.dedup();

        modules
    }
}
