pub mod ast;
pub mod codegen;
pub mod format;
pub mod lexer;
pub mod lsp;
pub mod parser;
pub mod sema;
pub mod span;

use span::CompileError;

/// Parse and type-check a program without invoking the C++ backend.
pub fn check(src: &str) -> Result<sema::TypedProgram, CompileError> {
    let tokens = lexer::tokenize(src)?;
    let ast = parser::parse(tokens)?;
    sema::analyze(&ast)
}

pub fn compile_to_cpp(src: &str) -> Result<String, CompileError> {
    let typed = check(src)?;
    Ok(codegen::emit_cpp(&typed))
}
