use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use libadwaita::{Application, ApplicationWindow};

use crate::telegram::accounts::AccountManager;
use crate::telegram::client::{Client, TdlibRuntime};
use crate::telegram::messages::MessageStore;
use crate::telegram::models::ChatStore;
use crate::ui::chat_view::MessageActionMenuLayout;
use crate::ui::login_wizard::LoginWizard;
use crate::ui::window::MainView;
use crate::app::settings::SharedSettings;

pub(crate) const THUMBNAIL_DOWNLOAD_PRIORITY: i32 = 32;
pub(crate) const VIDEO_DOWNLOAD_PRIORITY: i32 = 16;

pub(crate) struct AccountSession {
    pub(crate) client: Option<Rc<Client>>,
    pub(crate) wizard: Rc<LoginWizard>,
    pub(crate) ready: bool,
    pub(crate) wizard_requested: bool,
    pub(crate) chat_store: ChatStore,
    pub(crate) open_chat_id: Option<i64>,
    pub(crate) message_store: MessageStore,
    pub(crate) pending_reply_sends: HashMap<String, ReplyPreview>,
    pub(crate) next_reply_send_id: u64,
    pub(crate) pending_photo_paths_by_extra: HashMap<String, PathBuf>,
    pub(crate) photo_paths_by_message_id: HashMap<i64, PathBuf>,
    pub(crate) next_attachment_send_id: u64,
    pub(crate) downloaded_photo_paths: HashMap<i64, String>,
    pub(crate) requested_photo_file_ids: HashSet<i64>,
    pub(crate) requested_reply_message_ids: HashSet<(i64, i64)>,
    pub(crate) user_names: HashMap<i64, String>,
    pub(crate) requested_user_ids: HashSet<i64>,
    pub(crate) requested_chat_ids: HashSet<i64>,
    pub(crate) search_query: String,
    pub(crate) search_generation: u64,
    pub(crate) local_search_ids: Vec<i64>,
    pub(crate) server_search_ids: Vec<i64>,
    pub(crate) local_search_sent: bool,
    pub(crate) server_search_sent: bool,
    pub(crate) history_generation: u64,
    pub(crate) history_request_id: Option<u64>,
    pub(crate) next_history_request_id: u64,
    pub(crate) history_request_is_older: bool,
    pub(crate) oldest_message_id: Option<i64>,
    pub(crate) has_more_history: bool,
    pub(crate) initial_history_retry_attempted: bool,
    pub(crate) connection_state: Option<String>,
    pub(crate) connection_was_waiting: bool,
    pub(crate) logout_requested: bool,
    pub(crate) logout_completion: Option<Rc<dyn Fn()>>,
    pub(crate) user_id: Option<i64>,
    pub(crate) avatar_file_id: Option<i64>,
    pub(crate) chat_avatar_file_targets: HashMap<i64, ChatAvatarTarget>,
}

#[derive(Clone)]
pub(crate) struct ReplyPreview {
    pub(crate) target_chat_id: i64,
    pub(crate) target_message_id: i64,
    pub(crate) sender_name: Option<String>,
    pub(crate) text: Option<String>,
}

pub(crate) struct ApplicationState {
    pub(crate) app: Application,
    pub(crate) manager: Rc<RefCell<AccountManager>>,
    pub(crate) runtime: Option<Rc<TdlibRuntime>>,
    pub(crate) sessions: RefCell<HashMap<String, AccountSession>>,
    pub(crate) window: ApplicationWindow,
    pub(crate) main_view: MainView,
    pub(crate) active_account_id: RefCell<String>,
    pub(crate) wizard_account_id: RefCell<Option<String>>,
    pub(crate) send_on_enter: Rc<Cell<bool>>,
    pub(crate) hide_notification_content: Rc<Cell<bool>>,
    pub(crate) message_action_layout: Rc<Cell<MessageActionMenuLayout>>,
    pub(crate) settings: SharedSettings,
    pub(crate) sidebar_refresh_scheduled: Cell<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChatAvatarTarget {
    Chat(i64),
    User(i64),
}