use crate::ast::App;
use crate::verify::VerifyReport;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetId {
    SwiftUi,
    Compose,
}

impl TargetId {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "swiftui" => Some(Self::SwiftUi),
            "compose" | "jetpack-compose" | "jetpack_compose" => Some(Self::Compose),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::SwiftUi => "swiftui",
            Self::Compose => "compose",
        }
    }

    pub fn all() -> &'static [TargetId] {
        &[Self::SwiftUi, Self::Compose]
    }
}

impl fmt::Display for TargetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledBundle {
    pub target: String,
    pub files: BTreeMap<String, String>,
    pub permissions: Vec<String>,
}

#[derive(Debug, Error)]
pub enum CompileError {
    #[error("verification failed: {0:?}")]
    VerificationFailed(VerifyReport),
    #[error("unsupported target '{0}'")]
    UnsupportedTarget(String),
    #[error("{0}")]
    Internal(String),
}

pub trait TargetCompiler: Send + Sync {
    fn target(&self) -> TargetId;
    fn compile(&self, app: &App) -> Result<CompiledBundle, CompileError>;
}

#[derive(Default)]
pub struct CompilerRegistry {
    compilers: BTreeMap<String, Box<dyn TargetCompiler>>,
}

impl fmt::Debug for CompilerRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let targets: Vec<&str> = self.compilers.keys().map(String::as_str).collect();
        f.debug_struct("CompilerRegistry")
            .field("targets", &targets)
            .finish()
    }
}

impl CompilerRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, compiler: impl TargetCompiler + 'static) {
        let key = compiler.target().as_str().to_string();
        self.compilers.insert(key, Box::new(compiler));
    }

    pub fn supported_targets(&self) -> Vec<String> {
        self.compilers.keys().cloned().collect()
    }

    pub fn compile(&self, target: TargetId, app: &App) -> Result<CompiledBundle, CompileError> {
        let key = target.as_str();
        let compiler = self
            .compilers
            .get(key)
            .ok_or_else(|| CompileError::UnsupportedTarget(key.to_string()))?;
        compiler.compile(app)
    }

    pub fn compile_by_name(
        &self,
        target: &str,
        app: &App,
    ) -> Result<CompiledBundle, CompileError> {
        let Some(target_id) = TargetId::parse(target) else {
            return Err(CompileError::UnsupportedTarget(target.to_string()));
        };
        self.compile(target_id, app)
    }
}
