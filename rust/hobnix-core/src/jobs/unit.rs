//! The unit of a core job (ADR 0038 JR3): its name in the record once systemd is asked for it, and the end of a job whose unit never
//! started.

use super::record::ErrorInfo;
use super::store::Store;
use super::timestamp::now_iso;
use crate::{Error, Result};

impl Store {
    /// The systemd unit that runs the job `id`: a core job is claimed before its unit has a name, which comes from the job's id.
    ///
    /// # Errors
    /// `Failed` when the record cannot be locked, read or written back.
    pub fn set_unit(&self, id: &str, unit: &str) -> Result<()> {
        self.update(id, |record| {
            record.unit = Some(unit.to_string());
            Ok(())
        })
    }

    /// The job `id` ends `failed` before it ran: its unit could not be asked for or did not start (JR20). The error has the
    /// category `start` and the text `message`; there is no exit status, as no program of the job ran. Only a queued core job (one
    /// with details) is ended: any other record, such as that of a shell job, stays as it is.
    ///
    /// # Errors
    /// `Refused` for a job that is not queued or has no details; `Failed` when the record cannot be locked, read or written back.
    pub fn end_unstarted(&self, id: &str, message: &str) -> Result<()> {
        if !self.details_path(id)?.is_file() {
            return Err(Error::refused(format!("job {id} is not a core job")));
        }
        self.update(id, |record| {
            if record.state.as_deref() != Some("queued") {
                return Err(Error::refused(format!("job {id} is not queued")));
            }
            record.state = Some("failed".to_string());
            record.ended = Some(now_iso());
            record.waiting = None;
            record.error = Some(ErrorInfo {
                category: "start".to_string(),
                message: message.to_string(),
                ..Default::default()
            });
            Ok(())
        })?;
        self.remove_stamps_and_lock(id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::jobs::test_support::{TemporaryDirectory, new_job, read_file, sample_details};

    #[test]
    fn only_a_queued_core_job_ends_unstarted() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let shell = new_job(&store, "hs-job-pool-sync-1");
        let running = new_job(&store, "-");
        store
            .save_details(&running, &sample_details(None, serde_json::json!({})))
            .unwrap();
        store.run(&running).unwrap();
        for id in [shell, running] {
            let before = read_file(&store, &id);
            assert!(store.end_unstarted(&id, "no").is_err());
            assert_eq!(read_file(&store, &id), before);
        }
    }

    #[test]
    fn a_job_gets_its_unit_and_can_end_unstarted() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = new_job(&store, "-");
        store
            .save_details(&id, &sample_details(None, serde_json::json!({})))
            .unwrap();
        store.set_unit(&id, "hs-job-x").unwrap();
        store
            .end_unstarted(&id, "the job could not be started")
            .unwrap();
        let record = store.load(&id).unwrap();
        assert_eq!(record.unit.as_deref(), Some("hs-job-x"));
        assert_eq!(record.state.as_deref(), Some("failed"));
        assert!(record.ended.is_some() && record.exit.is_none());
        let error = record.error.unwrap();
        assert_eq!(error.category, "start");
        assert_eq!(error.message, "the job could not be started");
    }
}
