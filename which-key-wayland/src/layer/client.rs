use std::os::fd::{AsFd, OwnedFd};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use smithay_client_toolkit::{
    compositor::CompositorState,
    output::OutputState,
    reexports::client::{
        Connection, EventQueue, QueueHandle,
        globals::registry_queue_init,
        protocol::{wl_keyboard, wl_seat, wl_shm},
    },
    registry::RegistryState,
    seat::{SeatState, keyboard::Modifiers},
    shell::{
        WaylandSurface,
        wlr_layer::{KeyboardInteractivity, Layer, LayerShell, LayerSurface},
    },
    shm::{
        Shm,
        slot::{Buffer as SlotBuffer, SlotPool},
    },
};

pub mod compositor;
pub mod keyboard;
pub mod layer_shell;
pub mod output;
pub mod registry;
pub mod seat;
pub mod shm;

use crate::config::reloader::ConfigReloader;
use crate::config::{Footer, SYMBOL_INDICATOR};
use crate::{
    config::Config,
    ipc,
    keybind::{BindKind, KeyBindMap, key::Key, page::PageDirection},
    layer::{render::WkRender, text::WkText, unit::Size},
};

const CONFIG_WATCH_RETRY_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppState {
    Showing,
    Hidden,
    Exiting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OverlayToggleAction {
    Show,
    Hide,
    Ignore,
}

impl From<AppState> for OverlayToggleAction {
    fn from(value: AppState) -> Self {
        match value {
            AppState::Showing => OverlayToggleAction::Hide,
            AppState::Hidden => OverlayToggleAction::Show,
            AppState::Exiting => OverlayToggleAction::Ignore,
        }
    }
}

fn first_level_group(map: &KeyBindMap, key: Key) -> Option<Key> {
    map.map
        .get(&key)
        .is_some_and(|bind| matches!(&bind.bind, BindKind::Group(_)))
        .then_some(key)
}

pub struct WhichKey {
    pub registry_state: RegistryState,
    pub output_state: OutputState,
    pub seat_state: SeatState,
    pub compositor: CompositorState,
    pub layer_shell: LayerShell,
    pub shm: Shm,
    pub pool: SlotPool,
    pub buffer: Option<SlotBuffer>,
    pub layer: Option<LayerSurface>,
    pub keyboard: Option<wl_keyboard::WlKeyboard>,
    pub wl_seat: Option<wl_seat::WlSeat>,

    pub state: AppState,
    pub first_configure: bool,
    pub timeout: Duration,

    pub config: Rc<Config>,
    pub config_reloader: Option<ConfigReloader>,
    pub config_path: Option<PathBuf>,

    pub wk_text: WkText,
    pub next_cursor: Option<usize>,
    pub prev_cursor: Option<usize>,
    pub modifiers: Modifiers,
    pub key_path: Vec<Key>,
    pub navigation_root_depth: usize,
    pub last_key_time: Option<Instant>,

    pub dbus_rx: mpsc::Receiver<ipc::DBusCommand>,
    pub wake_fd: OwnedFd,
}

impl WhichKey {
    pub fn new(
        config: Config,
        config_path: Option<PathBuf>,
        dbus_rx: mpsc::Receiver<ipc::DBusCommand>,
        wake_fd: OwnedFd,
    ) -> (Self, EventQueue<Self>) {
        let mut wk_text = WkText::new(config.font.size, config.font.line_height);
        let init_height =
            WhichKey::calc_h(&config, &mut wk_text, None, PageDirection::Forward, &[]);

        let conn = Connection::connect_to_env().expect("Failed to connect to Wayland");
        let (globals, event_queue) = registry_queue_init(&conn).expect("Failed to init registry");
        let qh = event_queue.handle();

        let compositor = CompositorState::bind(&globals, &qh).expect("wl_compositor not available");
        let layer_shell = LayerShell::bind(&globals, &qh).expect("wlr_layer_shell not available");
        let shm = Shm::bind(&globals, &qh).expect("wl_shm not available");

        let pool = SlotPool::new((config.layout.width * 4 * init_height) as usize, &shm)
            .expect("Failed to create pool");

        (
            Self {
                registry_state: RegistryState::new(&globals),
                output_state: OutputState::new(&globals, &qh),
                seat_state: SeatState::new(&globals, &qh),
                compositor,
                layer_shell,
                shm,
                pool,
                buffer: None,
                layer: None,
                keyboard: None,
                wl_seat: None,

                state: AppState::Hidden,
                first_configure: true,
                timeout: Duration::from_millis(config.timeout as u64),

                config: Rc::new(config),
                config_reloader: config_path
                    .as_deref()
                    .and_then(|p| ConfigReloader::init(p, log::Level::Error)),
                config_path,

                wk_text,
                next_cursor: None,
                prev_cursor: None,
                modifiers: Modifiers::default(),
                key_path: Vec::new(),
                navigation_root_depth: 0,
                last_key_time: None,

                dbus_rx,
                wake_fd,
            },
            event_queue,
        )
    }
}

impl WhichKey {
    fn toggle_overlay_with_key(&mut self, qh: &QueueHandle<Self>, key: Option<Key>) {
        match OverlayToggleAction::from(self.state) {
            OverlayToggleAction::Show => self.show_overlay_with_key(qh, key),
            OverlayToggleAction::Hide => self.hide_overlay(),
            OverlayToggleAction::Ignore => {}
        }
    }

    pub fn hide_overlay(&mut self) {
        log::info!("Hiding overlay");
        self.key_path.clear();
        self.navigation_root_depth = 0;
        self.next_cursor = None;
        self.prev_cursor = None;
        self.last_key_time = None;
        self.buffer = None;
        self.layer = None;
        if let Some(kbd) = self.keyboard.take() {
            kbd.release();
        }
        self.state = AppState::Hidden;
    }

    fn show_overlay_with_key(&mut self, qh: &QueueHandle<Self>, key: Option<Key>) {
        if self.layer.is_some() {
            self.hide_overlay();
        }

        self.key_path.clear();
        self.navigation_root_depth = 0;
        if let Some(key) = key.and_then(|key| first_level_group(&self.config.bind, key)) {
            self.key_path.push(key);
            self.navigation_root_depth = 1;
        }

        let height = Self::calc_h(
            &self.config,
            &mut self.wk_text,
            None,
            PageDirection::Forward,
            &self.key_path,
        );

        let surface = self.compositor.create_surface(qh);
        let layer = self.layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Overlay,
            Some("wk_layer"),
            None,
        );

        layer.set_anchor(self.config.layout.anchor);
        layer.set_margin(
            self.config.layout.margin.top,
            self.config.layout.margin.right,
            self.config.layout.margin.bottom,
            self.config.layout.margin.left,
        );
        layer.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
        layer.set_size(self.config.layout.width, height);
        layer.commit();

        self.layer = Some(layer);
        self.first_configure = true;
        self.state = AppState::Showing;

        if self.keyboard.is_none()
            && let Some(ref seat) = self.wl_seat
        {
            match self.seat_state.get_keyboard(qh, seat, None) {
                Ok(kbd) => self.keyboard = Some(kbd),
                Err(e) => log::error!("Failed to create keyboard: {e}"),
            }
        }

        log::info!("Showing overlay");
    }

    pub fn run(&mut self, event_queue: &mut EventQueue<Self>) {
        let mut next_watch_retry = (self.config_path.is_some() && self.config_reloader.is_none())
            .then(|| Instant::now() + CONFIG_WATCH_RETRY_INTERVAL);

        loop {
            event_queue.dispatch_pending(self).unwrap();

            if next_watch_retry.is_some_and(|at| Instant::now() >= at) {
                next_watch_retry = self.ensure_config_watch(log::Level::Debug);
                if self.config_reloader.is_some()
                    && self.config_path.as_ref().is_some_and(|p| p.is_file())
                {
                    self.reload_config();
                }
            }

            while let Ok(cmd) = self.dbus_rx.try_recv() {
                match cmd {
                    ipc::DBusCommand::Show => {
                        log::debug!("DBus::Show");
                        self.toggle_overlay_with_key(&event_queue.handle(), None);
                    }
                    ipc::DBusCommand::ShowKey(key) => {
                        log::debug!("DBus::ShowKey({key})");
                        self.toggle_overlay_with_key(&event_queue.handle(), Some(key));
                    }
                    ipc::DBusCommand::Quit => {
                        log::debug!("DBus::Quit");
                        self.state = AppState::Exiting;
                    }
                    ipc::DBusCommand::Reload => {
                        log::debug!("DBus::Reload");
                        next_watch_retry = self.ensure_config_watch(log::Level::Error);
                        self.reload_config();
                    }
                }
            }

            match self.state {
                AppState::Exiting => {
                    log::info!("Exiting WhichKey");
                    break;
                }
                AppState::Showing => {
                    if self.timeout > Duration::ZERO
                        && let Some(last) = self.last_key_time
                        && last.elapsed() >= self.timeout
                    {
                        self.hide_overlay();
                    }
                }
                AppState::Hidden => {}
            }

            let poll_duration = match (self.state, self.last_key_time) {
                (AppState::Showing, Some(last)) if self.timeout > Duration::ZERO => {
                    self.timeout.checked_sub(last.elapsed())
                }
                _ => None,
            };

            let retry_duration =
                next_watch_retry.map(|at| at.saturating_duration_since(Instant::now()));
            let poll_duration = poll_duration.into_iter().chain(retry_duration).min();

            event_queue.flush().unwrap();
            if let Some(guard) = event_queue.prepare_read() {
                let wayland_fd = guard.connection_fd();
                let wake_borrowed = self.wake_fd.as_fd();

                let (dbus_woken, inotify_woken);
                {
                    let mut fds = vec![
                        rustix::event::PollFd::new(
                            &wayland_fd,
                            rustix::event::PollFlags::IN | rustix::event::PollFlags::ERR,
                        ),
                        rustix::event::PollFd::new(&wake_borrowed, rustix::event::PollFlags::IN),
                    ];
                    let inotify_fd = self.config_reloader.as_ref().map(|cr| cr.inotify_fd());
                    if let Some(fd) = &inotify_fd {
                        fds.push(rustix::event::PollFd::new(
                            fd,
                            rustix::event::PollFlags::IN | rustix::event::PollFlags::ERR,
                        ));
                    }
                    let ts = poll_duration.and_then(|d| rustix::event::Timespec::try_from(d).ok());
                    let _ = rustix::event::poll(&mut fds, ts.as_ref());
                    dbus_woken = fds[1].revents().contains(rustix::event::PollFlags::IN);
                    inotify_woken = fds.get(2).is_some_and(|fd| {
                        fd.revents().intersects(
                            rustix::event::PollFlags::IN | rustix::event::PollFlags::ERR,
                        )
                    });
                }

                let _ = guard.read();

                if dbus_woken {
                    let mut buf = [0u8; 8];
                    let _ = rustix::io::read(&self.wake_fd, &mut buf);
                }

                if inotify_woken && let Some(reloader) = self.config_reloader.as_mut() {
                    let changed = reloader.consume_inotify_events();
                    if !reloader.is_watching() {
                        self.config_reloader = None;
                        next_watch_retry = self.config_path.as_ref().map(|_| Instant::now());
                    } else if changed {
                        log::debug!("inotify -> config changed");
                        self.reload_config();
                    }
                }
            }
        }
    }

    fn ensure_config_watch(&mut self, failure_level: log::Level) -> Option<Instant> {
        if self.config_reloader.is_some() {
            return None;
        }

        let path = self.config_path.as_deref()?;
        self.config_reloader = ConfigReloader::init(path, failure_level);
        self.config_reloader
            .is_none()
            .then(|| Instant::now() + CONFIG_WATCH_RETRY_INTERVAL)
    }

    fn reload_config(&mut self) {
        let Some(path) = self.config_path.as_ref() else {
            return;
        };
        let new_config = Config::load(path);
        self.timeout = Duration::from_millis(new_config.timeout as u64);
        self.wk_text
            .set_metrics(new_config.font.size, new_config.font.line_height);
        self.config = Rc::new(new_config);
    }

    pub fn current_bind_map(&self) -> &KeyBindMap {
        let mut map = &self.config.bind;
        for key in &self.key_path {
            if let Some(bind) = map.map.get(key)
                && let BindKind::Group(group) = &bind.bind
            {
                map = group;
                continue;
            }
            break;
        }
        map
    }

    fn parent_bind_map(&self) -> &KeyBindMap {
        let mut map = &self.config.bind;
        let len = self.key_path.len();
        if len > 0 {
            for key in &self.key_path[..len - 1] {
                if let Some(bind) = map.map.get(key)
                    && let BindKind::Group(group) = &bind.bind
                {
                    map = group;
                    continue;
                }
                break;
            }
        }
        map
    }

    pub fn draw(&mut self, cursor: Option<usize>, direction: PageDirection) {
        let Some(ref layer) = self.layer else {
            return;
        };

        let width = self.config.layout.width;
        let height = Self::calc_h(
            &self.config,
            &mut self.wk_text,
            cursor,
            direction,
            &self.key_path,
        );

        let config = Rc::clone(&self.config);
        let max_items = self.config.layout.max_items as usize;
        let page = {
            let mut map = &config.bind;
            for key in &self.key_path {
                if let Some(bind) = map.map.get(key)
                    && let BindKind::Group(group) = &bind.bind
                {
                    map = group;
                    continue;
                }
                break;
            }
            let total = map.len();
            let page = map.page(cursor, direction, max_items);
            let page_start = match cursor {
                Some(c) => match direction {
                    PageDirection::Forward => (c + 1).min(total),
                    PageDirection::Backward => c.saturating_sub(max_items),
                },
                None => match direction {
                    PageDirection::Forward => 0,
                    PageDirection::Backward => total.saturating_sub(max_items),
                },
            };
            self.next_cursor = (!page.items.is_empty() && page_start + page.items.len() < total)
                .then(|| page_start + page.items.len() - 1);
            self.prev_cursor = (page_start > 0).then_some(page_start);
            page
        };

        let header = self.key_path.last().and_then(|last_key| {
            self.parent_bind_map()
                .map
                .get(last_key)
                .map(|bind| (last_key.to_string(), bind.desc.clone()))
        });
        let header_ref: Option<(&str, &str)> =
            header.as_ref().map(|(k, d)| (k.as_str(), d.as_str()));

        let (buffer, canvas) = self
            .pool
            .create_buffer(
                width as i32,
                height as i32,
                width as i32 * 4,
                wl_shm::Format::Abgr8888,
            )
            .expect("Failed to create buffer");

        layer.set_size(width, height);

        WkRender::draw(
            &self.config,
            &mut self.wk_text,
            Size::new(width, height),
            canvas,
            &page,
            header_ref,
        );

        layer
            .wl_surface()
            .damage_buffer(0, 0, width as i32, height as i32);

        layer.wl_surface().attach(Some(buffer.wl_buffer()), 0, 0);

        layer.commit();

        self.buffer = Some(buffer);
    }
}

impl WhichKey {
    pub fn calc_h(
        config: &Config,
        wk_text: &mut WkText,
        cursor: Option<usize>,
        direction: PageDirection,
        key_path: &[Key],
    ) -> u32 {
        let mut map = &config.bind;
        let mut last_key_desc = None;
        for key in key_path {
            if let Some(bind) = map.map.get(key)
                && let BindKind::Group(group) = &bind.bind
            {
                map = group;
                last_key_desc = Some(&bind.desc);
                continue;
            }
            break;
        }

        let separator = config.font.line_height.ceil() as u32;
        let usable_w = config.without_padding(config.layout.width);
        let header = last_key_desc.map_or(0, |d| wk_text.lines_h(d, usable_w));
        let mut total_lines =
            config.with_padding(0) + header + if header == 0 { 0 } else { separator };

        let entries = map.page(cursor, direction, config.layout.max_items as usize);
        let key_strings: Vec<String> = entries.items.iter().map(|(k, _)| k.to_string()).collect();
        let key_w = wk_text.max_width(key_strings.iter().map(|s| s.as_str()).collect());
        let padded_indicator = config.font.size.floor() as u32;
        let ind_w = wk_text.max_width(vec![SYMBOL_INDICATOR]) + padded_indicator + padded_indicator;
        let des_w = usable_w - key_w - ind_w;
        for (_, bind) in entries.items.iter() {
            let des_h = wk_text.lines_h(&bind.desc, des_w);
            total_lines += des_h;
        }

        let footer = wk_text.lines_h(&Footer::default().to_string(), usable_w);
        total_lines += separator + footer;

        total_lines
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::{
        config::parser::config_parse,
        keybind::{Bind, BindKind},
    };

    #[test]
    fn first_level_group_accepts_only_groups() {
        let group_key: Key = "a".parse().unwrap();
        let action_key: Key = "b".parse().unwrap();
        let missing_key: Key = "c".parse().unwrap();
        let mut map = BTreeMap::new();
        map.insert(
            group_key,
            Bind {
                bind: BindKind::Group(KeyBindMap::default()),
                desc: "Apps".to_string(),
                hide: None,
            },
        );
        map.insert(
            action_key,
            Bind {
                bind: BindKind::Action(Vec::new()),
                desc: "Browser".to_string(),
                hide: None,
            },
        );
        let map = KeyBindMap::new(map);

        assert!(first_level_group(&map, "a".parse().unwrap()).is_some());
        assert!(first_level_group(&map, "b".parse().unwrap()).is_none());
        assert!(first_level_group(&map, missing_key).is_none());
    }

    #[test]
    fn hidden_groups_can_be_opened_directly_from_config() {
        let config = config_parse(
            r#"
            bind {
                a { sh "echo visible"; }
                h hide=#true { sh "echo hidden"; }
                g hide=#true {
                    d { sh "echo default"; }
                    f hide=#false { sh "echo explicit"; }
                    h hide=#true { sh "echo hidden child"; }
                }
            }
            "#,
        )
        .unwrap();

        let root = &config.bind;
        let group_key: Key = "g".parse().unwrap();
        let hidden_key: Key = "h".parse().unwrap();
        let root_page = root.page(None, PageDirection::Forward, 10);
        assert_eq!(root_page.items.len(), 1);
        assert_eq!(root_page.items[0].0, &"a".parse::<Key>().unwrap());
        assert!(root.get_for_keypress(&group_key).is_none());
        assert!(root.get_for_keypress(&hidden_key).is_none());

        let shown_key = first_level_group(root, group_key).expect("show should find the group");
        let BindKind::Group(children) = &root.map[&shown_key].bind else {
            panic!("expected a group binding");
        };
        let child_page = children.page(None, PageDirection::Forward, 10);
        let child_keys: Vec<_> = child_page.items.into_iter().map(|(key, _)| key).collect();
        let default_key = "d".parse().unwrap();
        let explicit_key = "f".parse().unwrap();

        assert_eq!(child_keys, [&default_key, &explicit_key]);
        assert!(children.get_for_keypress(&default_key).is_some());
        assert!(children.get_for_keypress(&explicit_key).is_some());
        assert!(children.get_for_keypress(&hidden_key).is_none());
    }

    fn config_with_group() -> Config {
        let child_key: Key = "t".parse().unwrap();
        let group_key: Key = "a".parse().unwrap();
        let action_key: Key = "b".parse().unwrap();
        let mut children = BTreeMap::new();
        children.insert(
            child_key,
            Bind {
                bind: BindKind::Action(Vec::new()),
                desc: "Terminal".to_string(),
                hide: None,
            },
        );
        let mut root = BTreeMap::new();
        root.insert(
            group_key,
            Bind {
                bind: BindKind::Group(KeyBindMap::new(children)),
                desc: "Apps".to_string(),
                hide: None,
            },
        );
        root.insert(
            action_key,
            Bind {
                bind: BindKind::Action(Vec::new()),
                desc: "Browser".to_string(),
                hide: None,
            },
        );
        Config {
            bind: KeyBindMap::new(root),
            ..Config::default()
        }
    }

    #[test]
    #[ignore = "requires an available system font"]
    fn calc_h_falls_back_to_root_for_missing_or_action_path() {
        let config = config_with_group();
        let mut text = WkText::new(config.font.size, config.font.line_height);
        let root = WhichKey::calc_h(&config, &mut text, None, PageDirection::Forward, &[]);
        let missing = WhichKey::calc_h(
            &config,
            &mut text,
            None,
            PageDirection::Forward,
            &["z".parse().unwrap()],
        );
        let action = WhichKey::calc_h(
            &config,
            &mut text,
            None,
            PageDirection::Forward,
            &["b".parse().unwrap()],
        );

        assert_eq!(missing, root);
        assert_eq!(action, root);
    }

    #[test]
    #[ignore = "requires an available system font"]
    fn calc_h_handles_a_group_navigation_root() {
        let config = config_with_group();
        let mut text = WkText::new(config.font.size, config.font.line_height);

        let height = WhichKey::calc_h(
            &config,
            &mut text,
            None,
            PageDirection::Forward,
            &["a".parse().unwrap()],
        );

        assert!(height > config.with_padding(0));
    }

    #[test]
    fn overlay_toggle_action_follows_app_state() {
        assert_eq!(
            OverlayToggleAction::from(AppState::Showing),
            OverlayToggleAction::Hide
        );
        assert_eq!(
            OverlayToggleAction::from(AppState::Hidden),
            OverlayToggleAction::Show
        );
        assert_eq!(
            OverlayToggleAction::from(AppState::Exiting),
            OverlayToggleAction::Ignore
        );
    }
}
