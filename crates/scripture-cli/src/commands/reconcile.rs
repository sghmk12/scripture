use crate::cli::ReconcileArgs;
use crate::ctx::Ctx;

pub fn run(ctx: &Ctx, args: ReconcileArgs) -> anyhow::Result<u8> {
    crate::reconcile::run(ctx, args)
}
