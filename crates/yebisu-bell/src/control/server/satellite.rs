//! What the commands get from a satellite.

use super::{Shared, Talk};
use crate::{
    Error, Result,
    control::{Reply, Request},
    serve::Outpost,
};

pub(super) async fn answer(
    shared: &Shared,
    outpost: &Outpost,
    talk: &mut Talk,
    request: Request,
) -> Result<()> {
    match request {
        Request::Status => talk.say(&Reply::Status(Box::new(outpost.status()))).await,
        Request::Devices => {
            let devices = outpost.devices();
            talk.say(&Reply::HubDevices { devices }).await
        }
        Request::Accept { device, check } => {
            outpost.accept(device, check).await?;
            talk.say(&Reply::Accepted {}).await
        }
        Request::Join { code } => {
            let _only = shared
                .linking
                .try_lock()
                .map_err(|_| Error::Refused("another join is under way"))?;
            let (joined, devices) = outpost.join(&code).await?;
            let hub = joined.hub_name;
            talk.say(&Reply::Joined { hub, devices }).await
        }
        Request::Leave => {
            outpost.leave().await?;
            talk.say(&Reply::Unlinked {}).await
        }
        Request::AskTest => {
            let _only = shared
                .testing
                .try_lock()
                .map_err(|_| Error::Refused("another test question is open"))?;
            let asked = outpost.ask_test().await?;
            let question = asked.question;
            talk.say(&Reply::Asked { question }).await?;
            let told = tokio::select! {
                told = outpost.test_over(asked) => told?,
                () = talk.left() => return Ok(()),
            };
            talk.say(&Reply::TestOver(told)).await
        }
        Request::Revoke { .. }
        | Request::Pair { .. }
        | Request::ApnsCheck
        | Request::LinkNew
        | Request::Links
        | Request::Unlink { .. } => Err(Error::Refused(
            "this host is a satellite; run this command on its hub",
        )),
    }
}
