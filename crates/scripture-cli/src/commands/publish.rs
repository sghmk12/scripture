use crate::cli::PublishArgs;
use crate::ctx::Ctx;

pub fn run(ctx: &Ctx, args: PublishArgs) -> anyhow::Result<u8> {
    crate::reconcile::publish::run_command(ctx, args)
}
