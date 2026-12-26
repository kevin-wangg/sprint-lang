//! Omit local-only statements from the exported source as well as the executable.
use sprint::sema::{TypedExpr, TypedExprKind, TypedProgram, TypedStmt};

pub fn strip(program: &mut TypedProgram) {
    if !program.features.uses_debug && !program.features.uses_stress {
        return;
    }
    strip_block(&mut program.main_stmts);
    for f in &mut program.functions {
        strip_block(&mut f.body);
    }
    program.features.uses_stress = false;
    program.features.uses_debug = false;
}

fn strip_block(stmts: &mut Vec<TypedStmt>) {
    use TypedStmt::*;
    stmts.retain_mut(|stmt| {
        match stmt {
            StressBlock { .. }
            | Expr(TypedExpr {
                kind: TypedExprKind::DebugPrint(_),
                ..
            }) => return false,
            LocalFn(f) => strip_block(&mut f.body),
            If {
                then_body,
                else_body,
                ..
            } => {
                strip_block(then_body);
                if let Some(body) = else_body {
                    strip_block(body);
                }
            }
            ForRange { body, .. }
            | ForEach { body, .. }
            | While { body, .. }
            | UncheckedBlock { body } => strip_block(body),
            _ => {}
        }
        true
    });
}
