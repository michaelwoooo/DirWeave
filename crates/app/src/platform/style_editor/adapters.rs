use super::*;
pub(super) type Picker = flume::Receiver<Result<Option<std::path::PathBuf>, String>>;

impl Editor {
    fn start_picker(
        &mut self,
        pick: impl FnOnce(
            &dyn crate::shell::Shell,
            crate::shell::WindowRef,
        ) -> Result<Option<std::path::PathBuf>, String>
        + Send
        + 'static,
    ) {
        let owner = crate::shell::WindowRef::from_raw(self.root.0 as isize);
        let shell = self.shell.clone();
        let (tx, rx) = flume::bounded(1);
        self.picker = Some(rx);
        // A picker runs in a separate process that sends synchronous messages to
        // its owner. The editor must keep pumping those messages.
        crate::explorer::spawn_thread("configuration-picker", move || {
            let result = pick(&*shell, owner);
            if tx.send(result).is_ok() {
                wake(owner.raw());
            }
        });
    }
    pub(super) fn pick_background(&mut self) {
        let request = crate::shell::PickRequest {
            title: rust_i18n::t!("settings.background_pick_title").into_owned(),
            filter_name: rust_i18n::t!("settings.filter_images").into_owned(),
            patterns: "*.png;*.jpg;*.jpeg;*.jfif;*.gif;*.bmp;*.webp;*.tif;*.tiff".into(),
            folder: std::path::Path::new(self.draft.text("cfg_background_image", ""))
                .parent()
                .map(std::path::Path::to_owned),
        };
        let error = self.tr("image_error");
        self.start_picker(move |shell, owner| {
            shell
                .pick_file(&request, Some(owner))
                .map_err(|_| error.to_owned())
        });
    }
    pub(super) fn set_background(&mut self, path: String) {
        self.draft
            .values
            .insert("cfg_background_image".into(), path);
        self.build();
        self.dirty(self.modified());
        focus(self.control(IMAGE));
    }
    pub(super) fn finish_picker(&mut self) {
        let Some(rx) = &self.picker else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(flume::TryRecvError::Empty) => return,
            Err(flume::TryRecvError::Disconnected) => Err(self.tr("image_error").to_owned()),
        };
        self.picker = None;
        match result {
            Ok(Some(path)) => self.set_background(path.display().to_string()),
            Ok(None) => {}
            Err(e) => {
                alert(self.root, &e, MB_ICONWARNING);
            }
        }
    }
}
