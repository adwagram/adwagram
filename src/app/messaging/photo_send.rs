use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::thread;

use libadwaita::glib;
use serde_json::Value;

use crate::app::media::{
    remove_pending_photo_send, remove_photo_file, set_photo_request_path,
};
use crate::app::state::ApplicationState;
use crate::i18n::gettext_format;
use crate::telegram::attachments::prepare_photo_as_jpeg;
use crate::telegram::client::Client;

pub(super) fn spawn_prepared_photo_send(
    state: &Rc<ApplicationState>,
    client: Rc<Client>,
    account_id: String,
    source: String,
    destination: PathBuf,
    extra: String,
    pending_reply_extra: Option<String>,
    mut request: Value,
) -> bool {
    if source.is_empty() {
        remove_pending_photo_send(
            state,
            &account_id,
            pending_reply_extra.as_deref(),
            &destination,
        );
        return false;
    }

    let weak_state = Rc::downgrade(state);
    let completion_extra = extra.clone();
    let completion_account_id = account_id.clone();
    let completion_destination = destination.clone();
    let (completion_sender, completion_receiver) = async_channel::bounded(1);

    glib::MainContext::default().spawn_local(async move {
        let result = completion_receiver.recv().await;
        let error = match result {
            Ok(Ok(())) => return,
            Ok(Err(error)) => error,
            Err(error) => format!("Photo preparation task stopped unexpectedly: {error}"),
        };
        if let Some(state) = weak_state.upgrade() {
            remove_pending_photo_send(
                &state,
                &completion_account_id,
                Some(&completion_extra),
                &completion_destination,
            );
            state.main_view.show_toast(&gettext_format(
                "Could not prepare or queue photo: {error}",
                &[("error", &error)],
            ));
        } else {
            remove_photo_file(&completion_destination);
        }
    });

    let worker_client = client.as_ref().clone();
    let worker_sender = completion_sender.clone();
    let spawn_result = thread::Builder::new()
        .name("adwagram-photo-prepare".to_owned())
        .spawn(move || {
            let result = prepare_photo_as_jpeg(Path::new(&source), &destination).and_then(|()| {
                set_photo_request_path(&mut request, &destination)?;
                worker_client.send(request)
            });
            let _ = worker_sender.send_blocking(result);
        });

    if let Err(error) = spawn_result {
        let _ = completion_sender
            .try_send(Err(format!("Could not start image preparation: {error}")));
    }

    true
}