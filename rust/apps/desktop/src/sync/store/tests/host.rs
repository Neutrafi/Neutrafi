//! The computer as sync asks the app for it, with the real files.

use super::*;
use crate::sync::contract::{self, OutputOffer, TakeSound};
use crate::sync::Host;
use crate::CommandError;

struct PcHost {
    running: Running,
    this: ThisComputer,
    /// The connected outputs, by id and name.
    outputs: Vec<(String, String)>,
    pages: Arc<Mutex<Vec<String>>>,
}

impl Pc {
    /// `pages` gets the addresses that the app opens in the browser.
    pub(crate) fn host(
        &self,
        outputs: &[(&str, &str)],
        pages: Arc<Mutex<Vec<String>>>,
    ) -> Box<dyn Host> {
        let own = |(id, name): &(&str, &str)| ((*id).to_owned(), (*name).to_owned());
        Box::new(PcHost {
            running: self.running.clone(),
            this: self.this(),
            outputs: outputs.iter().map(own).collect(),
            pages,
        })
    }
}

impl Host for PcHost {
    fn this_computer(&self) -> Result<ThisComputer, String> {
        Ok(self.this.clone())
    }

    fn files(
        &self,
        device_id: Option<&str>,
        remember: Remember,
    ) -> Result<Box<dyn LocalStore + Send>, String> {
        let store = FileStore::on(self.running.files(), device_id.map(str::to_owned), remember)?;
        Ok(Box::new(store))
    }

    fn outputs_using(&self, doc: &DocRef) -> Vec<String> {
        outputs_using(&self.running.files().control(), doc)
    }

    fn plays(&self, doc: &DocRef) -> bool {
        plays_now(&self.running.files().control(), doc)
    }

    fn is_new_output(&self, output_id: &str) -> bool {
        self.running.files().control().sound_of(output_id).is_new()
    }

    fn output_offers(&self, computers: &[Document]) -> Result<Vec<OutputOffer>, CommandError> {
        let files = self.running.files();
        Ok(super::super::offers::offers_for(
            &files,
            computers,
            &self.outputs,
        ))
    }

    fn take_output_sounds(
        &self,
        computers: &[Document],
        take: &[TakeSound],
    ) -> Result<(), CommandError> {
        let files = self.running.files();
        super::super::offers::take_for(&files, computers, take, &self.outputs)
    }

    fn open_browser(&self, page: &str) -> Result<(), CommandError> {
        self.pages.lock().expect("pages").push(page.to_owned());
        Ok(())
    }

    fn window_is_open(&self) -> bool {
        true
    }

    fn publish(&self, _state: &contract::SyncState) {}
}
