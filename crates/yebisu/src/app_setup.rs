// Keep trust confirmation bound to the scanned target.
use crate::{
    app::Smoke,
    setup::{Job, Reply},
};
use gpui::Context;

impl Smoke {
    pub(crate) fn start_job(&mut self, job: Job, cx: &mut Context<Self>) {
        if self.setup.busy {
            return;
        }
        #[cfg(test)]
        self.setup.started.push(job.label());
        self.setup.busy = true;
        self.setup.loading = matches!(job, Job::Load);
        self.setup.pending = None;
        self.setup.status = "Working…".into();
        let epoch = self.setup.epoch;
        let work = cx.background_executor().spawn(async move {
            let result = crate::setup::execute(job);
            // Here, not with the reply: a cancelled job's is dropped.
            crate::host_env::forget_deleted(&result);
            crate::host_shell::forget_deleted(&result);
            result
        });
        cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                // Cancel bumps the epoch: a cancelled job's reply is dropped.
                if this.setup.epoch != epoch {
                    return;
                }
                this.apply_setup_result(result);
                this.open_pending_herdr(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn apply_setup_result(&mut self, result: crate::Result<Reply>) {
        self.shell.hosts_sheet.observe(&result);
        if let Ok(Reply::Loaded(target, _)) = &result {
            self.setup_input.set_text(target.clone());
        }
        if let Ok(Reply::Hosts(hosts, _)) = &result {
            self.setup_input.set_text(hosts.selected.clone());
        }
        if let Ok(Reply::Deleted(hosts, deleted)) = &result {
            self.hosts_after_delete(hosts, deleted);
        }
        let failed = self.setup.load_failed;
        self.setup.apply(result);
        if failed && !self.setup.load_failed {
            self.shell.hosts_sheet.hosts_known_again();
        }
    }
}
