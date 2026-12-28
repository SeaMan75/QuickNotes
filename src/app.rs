use crate::db::{AppSettings, Database, NoteNode, TagNode};
use crate::highlighter::MarkdownHighlighter;
use crate::hotkey::{
    AppSignal, HotkeyController, available_keys, format_hotkey, hide_window_native, vk_name,
};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::process::Command;
use std::sync::mpsc::Receiver;

pub struct NotesApp {
    db: Database,
    rx: Receiver<AppSignal>,
    hotkey_ctrl: HotkeyController,
    highlighter: MarkdownHighlighter,

    notes: Vec<NoteNode>,
    tags: Vec<TagNode>,

    selected_note_id: Option<i64>,
    edit_title: String,
    edit_content: String,
    is_dirty: bool,
    last_edit_time: Option<std::time::Instant>,

    current_note_tags: HashSet<i64>,

    selected_tag_filter: Option<i64>,
    filtered_note_ids_by_tag: Option<HashSet<i64>>,

    search_query: String,
    tag_search_query: String,
    settings: AppSettings,

    show_settings_window: bool,
    is_quitting: bool,

    new_note_parent: Option<Option<i64>>,
    new_note_name: String,
    focus_new_note: bool,

    new_tag_parent: Option<Option<i64>>,
    new_tag_name: String,
    focus_new_tag: bool,

    confirm_delete_note_id: Option<i64>,
    confirm_delete_tag_id: Option<i64>,
    confirm_detach_tag_id: Option<i64>,

    dragging_note_id: Option<i64>,
    dragging_tag_id: Option<i64>,

    last_window_rect: Option<egui::Rect>,
    last_editor_cursor: Option<egui::text::CCursorRange>,
    last_cursor_screen_pos: Option<egui::Pos2>,
    scroll_to_cursor: bool,

    slash_selected_idx: usize,
    slash_dismissed_at: Option<usize>,
    inline_tag_popup_open: bool,
    inline_tag_input: String,
    inline_tag_focus: bool,
    inline_tag_pos: egui::Pos2,
}

impl NotesApp {
    pub fn new(
        db: Database,
        rx: Receiver<AppSignal>,
        hotkey_ctrl: HotkeyController,
        ctx: egui::Context,
    ) -> Self {
        ctx.options_mut(|o| o.input_options.max_click_dist = 6.0);
        let mut settings = db.load_settings();

        settings.autostart = is_autostart_enabled();
        apply_ui_font_size(&ctx, settings.ui_font_size);

        let initial_level = if settings.always_on_top {
            egui::WindowLevel::AlwaysOnTop
        } else {
            egui::WindowLevel::Normal
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(initial_level));

        let notes = db.get_all_notes().unwrap_or_default();
        let tags = db.get_all_tags().unwrap_or_default();

        let mut app = Self {
            db,
            rx,
            hotkey_ctrl,
            highlighter: MarkdownHighlighter::default(),
            notes,
            tags,
            selected_note_id: None,
            edit_title: String::new(),
            edit_content: String::new(),
            is_dirty: false,
            last_edit_time: None,
            current_note_tags: HashSet::new(),

            selected_tag_filter: None,
            filtered_note_ids_by_tag: None,
            search_query: String::new(),
            tag_search_query: String::new(),
            settings,
            show_settings_window: false,
            is_quitting: false,
            new_note_parent: None,
            new_note_name: String::new(),
            focus_new_note: false,
            new_tag_parent: None,
            new_tag_name: String::new(),
            focus_new_tag: false,
            confirm_delete_note_id: None,
            confirm_delete_tag_id: None,
            confirm_detach_tag_id: None,
            dragging_note_id: None,
            dragging_tag_id: None,
            last_window_rect: None,
            last_editor_cursor: None,
            last_cursor_screen_pos: None,
            scroll_to_cursor: false,
            slash_selected_idx: 0,
            slash_dismissed_at: None,
            inline_tag_popup_open: false,
            inline_tag_input: String::new(),
            inline_tag_focus: false,
            inline_tag_pos: egui::Pos2::ZERO,
        };

        let target_id = app
            .settings
            .last_note_id
            .filter(|&id| app.notes.iter().any(|n| n.id == id))
            .or_else(|| app.notes.first().map(|n| n.id));

        if let Some(id) = target_id {
            app.select_note(id);
        }

        app
    }

    fn reload_data(&mut self) {
        self.notes = self.db.get_all_notes().unwrap_or_default();
        self.tags = self.db.get_all_tags().unwrap_or_default();
        if let Some(tag_id) = self.selected_tag_filter {
            self.filtered_note_ids_by_tag = self.db.get_notes_for_tag_subtree(tag_id).ok();
        } else {
            self.filtered_note_ids_by_tag = None;
        }
        if let Some(nid) = self.selected_note_id {
            self.current_note_tags = self.db.get_note_tags(nid).unwrap_or_default();
        }
    }

    fn ensure_matching_note_selected(&mut self) {
        let has_active_filter =
            self.selected_tag_filter.is_some() || !self.search_query.trim().is_empty();
        if !has_active_filter {
            return;
        }

        let direct = self.compute_direct_matching_notes();
        let need_switch = match self.selected_note_id {
            Some(curr) => !direct.contains(&curr),
            None => true,
        };

        if need_switch {
            if let Some(first_id) = self.find_first_matching_in_tree(None, &direct) {
                self.select_note(first_id);
            } else {
                self.save_current_if_dirty();
                self.selected_note_id = None;
                self.edit_title.clear();
                self.edit_content.clear();
                self.current_note_tags.clear();
            }
        }
    }

    fn apply_tag_filter(&mut self, tag_id: Option<i64>) {
        self.selected_tag_filter = tag_id;
        self.reload_data();
        self.ensure_matching_note_selected();
    }

    fn find_first_matching_in_tree(
        &self,
        parent_id: Option<i64>,
        direct: &HashSet<i64>,
    ) -> Option<i64> {
        for note in self.notes.iter().filter(|n| n.parent_id == parent_id) {
            if direct.contains(&note.id) {
                return Some(note.id);
            }
            if let Some(found) = self.find_first_matching_in_tree(Some(note.id), direct) {
                return Some(found);
            }
        }
        None
    }

    fn save_current_if_dirty(&mut self) {
        if self.is_dirty {
            if let Some(id) = self.selected_note_id {
                let _ = self
                    .db
                    .update_note(id, &self.edit_title, &self.edit_content);
                self.is_dirty = false;
                self.reload_data();
            }
        }
    }

    fn select_note(&mut self, id: i64) {
        self.save_current_if_dirty();
        self.confirm_delete_note_id = None;
        self.confirm_detach_tag_id = None;
        self.last_editor_cursor = None;
        if let Some(note) = self.notes.iter().find(|n| n.id == id).cloned() {
            self.selected_note_id = Some(note.id);
            self.edit_title = note.title;
            self.edit_content = note.content;
            self.is_dirty = false;
            self.current_note_tags = self.db.get_note_tags(note.id).unwrap_or_default();

            if self.settings.last_note_id != Some(note.id) {
                self.settings.last_note_id = Some(note.id);
                self.db.save_settings(&self.settings);
            }
        }
        self.inline_tag_popup_open = false;
        self.inline_tag_input.clear();
        self.slash_dismissed_at = None;
    }

    fn start_quick_note(&mut self) {
        self.save_current_if_dirty();
        self.new_note_parent = Some(self.selected_note_id);
        self.new_note_name.clear();
        self.focus_new_note = true;
    }

    fn is_note_descendant(&self, candidate_descendant: i64, ancestor_id: i64) -> bool {
        if candidate_descendant == ancestor_id {
            return true;
        }
        let parent_map: HashMap<i64, Option<i64>> =
            self.notes.iter().map(|n| (n.id, n.parent_id)).collect();
        let mut cur = Some(candidate_descendant);
        while let Some(id) = cur {
            if id == ancestor_id {
                return true;
            }
            cur = parent_map.get(&id).copied().flatten();
        }
        false
    }

    fn is_tag_descendant(&self, candidate_descendant: i64, ancestor_id: i64) -> bool {
        if candidate_descendant == ancestor_id {
            return true;
        }
        let parent_map: HashMap<i64, Option<i64>> =
            self.tags.iter().map(|t| (t.id, t.parent_id)).collect();
        let mut cur = Some(candidate_descendant);
        while let Some(id) = cur {
            if id == ancestor_id {
                return true;
            }
            cur = parent_map.get(&id).copied().flatten();
        }
        false
    }

    fn get_tag_full_path(&self, tag_id: i64) -> String {
        let map: HashMap<i64, (&str, Option<i64>)> = self
            .tags
            .iter()
            .map(|t| (t.id, (t.name.as_str(), t.parent_id)))
            .collect();

        let mut parts = Vec::new();
        let mut cur = Some(tag_id);
        while let Some(id) = cur {
            if let Some(&(name, parent_id)) = map.get(&id) {
                parts.push(name);
                cur = parent_id;
            } else {
                break;
            }
        }
        parts.reverse();
        parts.join("/")
    }

    fn assign_tag_clean(&mut self, note_id: i64, tag_id: i64) {
        let parent_map: HashMap<i64, Option<i64>> =
            self.tags.iter().map(|t| (t.id, t.parent_id)).collect();

        let mut cur = parent_map.get(&tag_id).copied().flatten();
        while let Some(pid) = cur {
            if self.current_note_tags.contains(&pid) {
                let _ = self.db.toggle_note_tag(note_id, pid);
            }
            cur = parent_map.get(&pid).copied().flatten();
        }

        if !self.current_note_tags.contains(&tag_id) {
            let _ = self.db.toggle_note_tag(note_id, tag_id);
        }
    }

    fn save_window_geometry(&mut self) {
        self.settings.last_note_id = self.selected_note_id;
        if let Some(rect) = self.last_window_rect {
            self.settings.window_x = Some(rect.min.x);
            self.settings.window_y = Some(rect.min.y);
            self.settings.window_width = Some(rect.width());
            self.settings.window_height = Some(rect.height());
        }
        self.db.save_settings(&self.settings);
    }

    fn hide_to_tray(&mut self) {
        self.save_current_if_dirty();
        self.save_window_geometry();
        self.confirm_delete_note_id = None;
        self.confirm_delete_tag_id = None;
        self.confirm_detach_tag_id = None;
        self.dragging_note_id = None;
        self.dragging_tag_id = None;
        self.inline_tag_popup_open = false;
        self.inline_tag_input.clear();
        self.slash_dismissed_at = None;

        hide_window_native();
    }

    fn handle_signals(&mut self, ctx: &egui::Context) {
        while let Ok(sig) = self.rx.try_recv() {
            match sig {
                AppSignal::ToggleVisibility => {
                    self.confirm_delete_note_id = None;
                    self.confirm_delete_tag_id = None;
                    self.confirm_detach_tag_id = None;
                    self.dragging_note_id = None;
                    self.dragging_tag_id = None;
                    let level = if self.settings.always_on_top {
                        egui::WindowLevel::AlwaysOnTop
                    } else {
                        egui::WindowLevel::Normal
                    };
                    ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
                    ctx.request_repaint();
                }
                AppSignal::Quit => {
                    self.save_current_if_dirty();
                    self.save_window_geometry();
                    self.is_quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn handle_zoom(&mut self, ctx: &egui::Context) {
        let (scroll_y, plus, minus) = ctx.input(|i| {
            let ctrl = i.modifiers.ctrl || i.modifiers.command;
            let sy = if ctrl { i.raw_scroll_delta.y } else { 0.0 };
            let p = ctrl && (i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals));
            let m = ctrl && i.key_pressed(egui::Key::Minus);
            (sy, p, m)
        });

        let mut changed = false;
        if scroll_y > 0.0 || plus {
            self.settings.editor_font_size = (self.settings.editor_font_size + 1.0).min(36.0);
            changed = true;
        } else if scroll_y < 0.0 || minus {
            self.settings.editor_font_size = (self.settings.editor_font_size - 1.0).max(10.0);
            changed = true;
        }

        if changed {
            self.db.save_settings(&self.settings);
        }
    }

    fn compute_direct_matching_notes(&self) -> HashSet<i64> {
        let q = self.search_query.trim().to_lowercase();
        let mut direct_match = HashSet::new();

        for n in &self.notes {
            let tag_ok = match &self.filtered_note_ids_by_tag {
                Some(allowed) => allowed.contains(&n.id),
                None => true,
            };
            let search_ok = if q.is_empty() {
                true
            } else {
                n.title.to_lowercase().contains(&q) || n.content.to_lowercase().contains(&q)
            };

            if tag_ok && search_ok {
                direct_match.insert(n.id);
            }
        }
        direct_match
    }

    fn compute_visible_notes(&self) -> HashSet<i64> {
        let direct_match = self.compute_direct_matching_notes();

        let parent_map: HashMap<i64, Option<i64>> =
            self.notes.iter().map(|n| (n.id, n.parent_id)).collect();
        let mut visible = direct_match.clone();
        for mut id in direct_match {
            while let Some(Some(pid)) = parent_map.get(&id) {
                visible.insert(*pid);
                id = *pid;
            }
        }
        visible
    }

    fn compute_visible_tags(&self) -> Option<HashSet<i64>> {
        let q = self.tag_search_query.trim().to_lowercase();
        if q.is_empty() {
            return None;
        }

        let mut direct_match = HashSet::new();
        for t in &self.tags {
            let full_path = self.get_tag_full_path(t.id).to_lowercase();
            if full_path.contains(&q) {
                direct_match.insert(t.id);
            }
        }

        let parent_map: HashMap<i64, Option<i64>> =
            self.tags.iter().map(|t| (t.id, t.parent_id)).collect();
        let mut visible = direct_match.clone();
        for mut id in direct_match {
            while let Some(Some(pid)) = parent_map.get(&id) {
                visible.insert(*pid);
                id = *pid;
            }
        }
        Some(visible)
    }

    fn render_inline_new_note_input(&mut self, ui: &mut egui::Ui, parent: Option<i64>) {
        let mut submit = false;
        let mut cancel = false;

        ui.horizontal(|ui| {
            ui.add_space(16.0);
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.new_note_name)
                    .desired_width(120.0)
                    .hint_text("Новая тема..."),
            );
            if self.focus_new_note {
                r.request_focus();
                self.focus_new_note = false;
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                submit = true;
            }
            if ui.small_button("OK").clicked() {
                submit = true;
            }
            if ui.small_button("×").clicked() {
                cancel = true;
            }
        });

        if cancel {
            self.new_note_parent = None;
            self.new_note_name.clear();
        } else if submit {
            let title = self.new_note_name.trim().to_string();
            self.new_note_parent = None;
            self.new_note_name.clear();
            if !title.is_empty() {
                if let Ok(new_id) = self.db.create_note(parent, &title, "") {
                    self.reload_data();
                    self.select_note(new_id);
                }
            }
        }
    }

    fn render_note_row_controls(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        node: &NoteNode,
        is_selected: bool,
    ) {
        let is_dragged = self.dragging_note_id == Some(node.id);
        let label_text = if is_dragged {
            egui::RichText::new(&node.title)
                .italics()
                .color(egui::Color32::from_rgb(255, 210, 115))
        } else if is_selected {
            egui::RichText::new(&node.title)
                .strong()
                .color(egui::Color32::from_rgb(130, 195, 255))
        } else {
            egui::RichText::new(&node.title).color(egui::Color32::from_rgb(215, 220, 228))
        };

        let mut btn = egui::Button::new(label_text)
            .selected(is_selected)
            .sense(egui::Sense::click_and_drag());
        if !is_selected {
            btn = btn.frame(false);
        }

        let resp = ui
            .add(btn)
            .on_hover_text("Клик — открыть | Перетащите на другую тему или заголовок «Темы»");

        if resp.clicked() {
            self.select_note(node.id);
        }

        if resp.drag_started() {
            self.dragging_note_id = Some(node.id);
        }

        if let Some(drag_id) = self.dragging_note_id {
            if drag_id != node.id && !self.is_note_descendant(node.id, drag_id) {
                if ui.rect_contains_pointer(resp.rect) {
                    let pointer_y = ctx.input(|i| {
                        i.pointer
                            .hover_pos()
                            .map(|p| p.y)
                            .unwrap_or(resp.rect.center().y)
                    });
                    let rel_y = (pointer_y - resp.rect.top()) / resp.rect.height().max(1.0);

                    if rel_y < 0.25 {
                        // Линия сверху — переместить ДО этой темы на том же уровне
                        ui.painter().line_segment(
                            [resp.rect.left_top(), resp.rect.right_top()],
                            egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(110, 220, 140)),
                        );
                        if ctx.input(|i| i.pointer.any_released()) {
                            let _ = self.db.reorder_note_relative(drag_id, node.id, true);
                            self.dragging_note_id = None;
                            self.reload_data();
                        }
                    } else if rel_y > 0.75 {
                        // Линия снизу — переместить ПОСЛЕ этой темы на том же уровне
                        ui.painter().line_segment(
                            [resp.rect.left_bottom(), resp.rect.right_bottom()],
                            egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(110, 220, 140)),
                        );
                        if ctx.input(|i| i.pointer.any_released()) {
                            let _ = self.db.reorder_note_relative(drag_id, node.id, false);
                            self.dragging_note_id = None;
                            self.reload_data();
                        }
                    } else {
                        // Рамка вокруг — сделать подтемой
                        ui.painter().rect_stroke(
                            resp.rect.expand(2.0),
                            4.0,
                            egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(110, 190, 255)),
                            egui::StrokeKind::Inside,
                        );
                        if ctx.input(|i| i.pointer.any_released()) {
                            let _ = self.db.move_note(drag_id, Some(node.id));
                            self.dragging_note_id = None;
                            self.reload_data();
                        }
                    }
                }
            }
        }

        if ui
            .small_button("+")
            .on_hover_text("Добавить подзаметку сюда")
            .clicked()
        {
            self.new_note_parent = Some(Some(node.id));
            self.new_note_name.clear();
            self.focus_new_note = true;
        }

        let is_confirming = self.confirm_delete_note_id == Some(node.id);
        let del_btn = if is_confirming {
            egui::Button::new(
                egui::RichText::new("🗑?")
                    .color(egui::Color32::WHITE)
                    .strong(),
            )
            .fill(egui::Color32::from_rgb(190, 45, 45))
            .small()
        } else {
            egui::Button::new("🗑").small()
        };

        let del_resp = ui
            .add(del_btn)
            .on_hover_text("Удалить тему и все её подтемы");

        if is_confirming {
            if !del_resp.has_focus() {
                del_resp.request_focus();
            }
            if del_resp.clicked() {
                let _ = self.db.delete_note(node.id);
                if self.selected_note_id == Some(node.id) {
                    self.selected_note_id = None;
                    self.is_dirty = false;
                }
                self.confirm_delete_note_id = None;
                self.reload_data();
                if self.selected_note_id.is_none() {
                    if let Some(first) = self.notes.first().cloned() {
                        self.select_note(first.id);
                    }
                }
            } else if del_resp.lost_focus()
                || ctx.input(|i| i.pointer.any_click() && !del_resp.hovered())
            {
                self.confirm_delete_note_id = None;
            }
        } else if del_resp.clicked() {
            self.confirm_delete_note_id = Some(node.id);
            del_resp.request_focus();
        }
    }

    fn render_note_tree(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        parent_id: Option<i64>,
        visible_ids: &HashSet<i64>,
    ) {
        let children: Vec<NoteNode> = self
            .notes
            .iter()
            .filter(|n| n.parent_id == parent_id && visible_ids.contains(&n.id))
            .cloned()
            .collect();

        for node in children {
            let has_children = self
                .notes
                .iter()
                .any(|n| n.parent_id == Some(node.id) && visible_ids.contains(&n.id));
            let adding_child_here = self.new_note_parent == Some(Some(node.id));
            let is_selected = self.selected_note_id == Some(node.id);

            if has_children || adding_child_here {
                let id = ui.make_persistent_id(format!("note_tree_{}", node.id));
                let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
                    ui.ctx(),
                    id,
                    true,
                );
                if adding_child_here {
                    state.set_open(true);
                }
                state
                    .show_header(ui, |ui| {
                        self.render_note_row_controls(ui, ctx, &node, is_selected);
                    })
                    .body(|ui| {
                        self.render_note_tree(ui, ctx, Some(node.id), visible_ids);
                        if adding_child_here {
                            self.render_inline_new_note_input(ui, Some(node.id));
                        }
                    });
            } else {
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    self.render_note_row_controls(ui, ctx, &node, is_selected);
                });
            }
        }

        if parent_id.is_none() && self.new_note_parent == Some(None) {
            self.render_inline_new_note_input(ui, None);
        }
    }

    fn render_inline_new_tag_input(&mut self, ui: &mut egui::Ui, parent: Option<i64>) {
        let mut submit = false;
        let mut cancel = false;

        ui.horizontal(|ui| {
            ui.add_space(16.0);
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.new_tag_name)
                    .desired_width(110.0)
                    .hint_text("Новый тег..."),
            );
            if self.focus_new_tag {
                r.request_focus();
                self.focus_new_tag = false;
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                submit = true;
            }
            if ui.small_button("OK").clicked() {
                submit = true;
            }
            if ui.small_button("×").clicked() {
                cancel = true;
            }
        });

        if cancel {
            self.new_tag_parent = None;
            self.new_tag_name.clear();
        } else if submit {
            let name = self.new_tag_name.trim().to_string();
            self.new_tag_parent = None;
            self.new_tag_name.clear();
            if !name.is_empty() {
                let _ = self.db.create_tag(parent, &name);
                self.reload_data();
            }
        }
    }

    fn render_tag_row_controls(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tag: &TagNode,
        is_filtering: bool,
        is_assigned: bool,
    ) {
        if self.selected_note_id.is_some() {
            let mut checked = is_assigned;
            if ui
                .checkbox(&mut checked, "")
                .on_hover_text("Привязать/отвязать этот тег к открытой заметке")
                .changed()
            {
                if let Some(nid) = self.selected_note_id {
                    if checked {
                        self.assign_tag_clean(nid, tag.id);
                    } else {
                        let _ = self.db.toggle_note_tag(nid, tag.id);
                    }
                    self.reload_data();
                    self.ensure_matching_note_selected();
                }
            }
        }

        let is_dragged = self.dragging_tag_id == Some(tag.id);
        let label_text = if is_dragged {
            egui::RichText::new(format!("#{}", tag.name))
                .italics()
                .color(egui::Color32::from_rgb(255, 210, 115))
        } else if is_filtering {
            egui::RichText::new(format!("#{}", tag.name))
                .strong()
                .color(egui::Color32::from_rgb(130, 195, 255))
        } else {
            egui::RichText::new(format!("#{}", tag.name))
                .color(egui::Color32::from_rgb(205, 212, 222))
        };

        let mut btn = egui::Button::new(label_text)
            .selected(is_filtering)
            .sense(egui::Sense::click_and_drag());
        if !is_filtering {
            btn = btn.frame(false);
        }

        let resp = ui
            .add(btn)
            .on_hover_text("Клик — фильтр | Перетащите на другой тег или заголовок «Теги»");

        if resp.clicked() {
            if is_filtering {
                self.apply_tag_filter(None);
            } else {
                self.apply_tag_filter(Some(tag.id));
            }
        }

        if resp.drag_started() {
            self.dragging_tag_id = Some(tag.id);
        }

        if let Some(drag_id) = self.dragging_tag_id {
            if drag_id != tag.id && !self.is_tag_descendant(tag.id, drag_id) {
                if ui.rect_contains_pointer(resp.rect) {
                    ui.painter().rect_stroke(
                        resp.rect.expand(2.0),
                        4.0,
                        egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(110, 190, 255)),
                        egui::StrokeKind::Inside,
                    );
                    if ctx.input(|i| i.pointer.any_released()) {
                        let _ = self.db.move_tag(drag_id, Some(tag.id));
                        self.dragging_tag_id = None;
                        self.reload_data();
                    }
                }
            }
        }

        if ui
            .small_button("+")
            .on_hover_text("Создать подтег сюда")
            .clicked()
        {
            self.new_tag_parent = Some(Some(tag.id));
            self.new_tag_name.clear();
            self.focus_new_tag = true;
        }

        let is_confirming = self.confirm_delete_tag_id == Some(tag.id);
        let del_btn = if is_confirming {
            egui::Button::new(
                egui::RichText::new("🗑?")
                    .color(egui::Color32::WHITE)
                    .strong(),
            )
            .fill(egui::Color32::from_rgb(190, 45, 45))
            .small()
        } else {
            egui::Button::new("🗑").small()
        };

        let del_resp = ui
            .add(del_btn)
            .on_hover_text("Удалить тег и все его подтеги");

        if is_confirming {
            if !del_resp.has_focus() {
                del_resp.request_focus();
            }
            if del_resp.clicked() {
                if self.selected_tag_filter == Some(tag.id) {
                    self.selected_tag_filter = None;
                }
                let _ = self.db.delete_tag(tag.id);
                self.confirm_delete_tag_id = None;
                self.reload_data();
            } else if del_resp.lost_focus()
                || ctx.input(|i| i.pointer.any_click() && !del_resp.hovered())
            {
                self.confirm_delete_tag_id = None;
            }
        } else if del_resp.clicked() {
            self.confirm_delete_tag_id = Some(tag.id);
            del_resp.request_focus();
        }
    }

    fn render_tag_tree(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        parent_id: Option<i64>,
        visible_tags: Option<&HashSet<i64>>,
    ) {
        let is_visible = |id: i64| visible_tags.map_or(true, |set| set.contains(&id));

        let children: Vec<TagNode> = self
            .tags
            .iter()
            .filter(|t| t.parent_id == parent_id && is_visible(t.id))
            .cloned()
            .collect();

        for tag in children {
            let has_children = self
                .tags
                .iter()
                .any(|t| t.parent_id == Some(tag.id) && is_visible(t.id));
            let adding_child_here = self.new_tag_parent == Some(Some(tag.id));
            let is_filtering = self.selected_tag_filter == Some(tag.id);
            let is_assigned = self.current_note_tags.contains(&tag.id);

            if has_children || adding_child_here {
                let id = ui.make_persistent_id(format!("tag_tree_{}", tag.id));
                let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
                    ui.ctx(),
                    id,
                    true,
                );
                if adding_child_here || visible_tags.is_some() {
                    state.set_open(true);
                }
                state
                    .show_header(ui, |ui| {
                        self.render_tag_row_controls(ui, ctx, &tag, is_filtering, is_assigned);
                    })
                    .body(|ui| {
                        self.render_tag_tree(ui, ctx, Some(tag.id), visible_tags);
                        if adding_child_here {
                            self.render_inline_new_tag_input(ui, Some(tag.id));
                        }
                    });
            } else {
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    self.render_tag_row_controls(ui, ctx, &tag, is_filtering, is_assigned);
                });
            }
        }

        if parent_id.is_none() && self.new_tag_parent == Some(None) {
            self.render_inline_new_tag_input(ui, None);
        }
    }

    fn render_settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings_window {
            return;
        }

        let mut open = self.show_settings_window;
        let mut changed = false;

        egui::Window::new("⚙ Настройки")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.heading("Горячая клавиша вызова окна");
                ui.add_space(4.0);

                ui.horizontal(|ui| {
                    let mut ctrl = (self.settings.hotkey_mods & 2) != 0;
                    let mut alt = (self.settings.hotkey_mods & 1) != 0;
                    let mut shift = (self.settings.hotkey_mods & 4) != 0;
                    let mut win = (self.settings.hotkey_mods & 8) != 0;

                    if ui.checkbox(&mut ctrl, "Ctrl").changed() {
                        if ctrl {
                            self.settings.hotkey_mods |= 2;
                        } else {
                            self.settings.hotkey_mods &= !2;
                        }
                        changed = true;
                    }
                    if ui.checkbox(&mut alt, "Alt").changed() {
                        if alt {
                            self.settings.hotkey_mods |= 1;
                        } else {
                            self.settings.hotkey_mods &= !1;
                        }
                        changed = true;
                    }
                    if ui.checkbox(&mut shift, "Shift").changed() {
                        if shift {
                            self.settings.hotkey_mods |= 4;
                        } else {
                            self.settings.hotkey_mods &= !4;
                        }
                        changed = true;
                    }
                    if ui.checkbox(&mut win, "Win").changed() {
                        if win {
                            self.settings.hotkey_mods |= 8;
                        } else {
                            self.settings.hotkey_mods &= !8;
                        }
                        changed = true;
                    }

                    egui::ComboBox::from_id_salt("hotkey_vk_combo")
                        .selected_text(vk_name(self.settings.hotkey_vk))
                        .width(90.0)
                        .show_ui(ui, |ui| {
                            for &(code, label) in available_keys() {
                                if ui
                                    .selectable_value(&mut self.settings.hotkey_vk, code, label)
                                    .changed()
                                {
                                    changed = true;
                                }
                            }
                        });
                });

                ui.label(
                    egui::RichText::new(format!(
                        "Текущая комбинация: {}",
                        format_hotkey(self.settings.hotkey_mods, self.settings.hotkey_vk)
                    ))
                    .color(egui::Color32::from_rgb(130, 195, 255)),
                );

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);

                ui.heading("Окно и система");
                ui.add_space(4.0);

                if ui
                    .checkbox(
                        &mut self.settings.always_on_top,
                        "Закреплять поверх всех окон (Always on Top)",
                    )
                    .changed()
                {
                    let level = if self.settings.always_on_top {
                        egui::WindowLevel::AlwaysOnTop
                    } else {
                        egui::WindowLevel::Normal
                    };
                    ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
                    changed = true;
                }

                if ui
                    .checkbox(&mut self.settings.autostart, "Запуск при старте системы")
                    .changed()
                {
                    set_autostart(self.settings.autostart);
                    changed = true;
                }

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);

                ui.heading("Шрифты");
                ui.add_space(4.0);

                ui.horizontal(|ui| {
                    ui.label("Размер шрифта интерфейса (GUI):");
                    if ui
                        .add(
                            egui::Slider::new(&mut self.settings.ui_font_size, 11.0..=22.0)
                                .step_by(1.0)
                                .suffix(" pt"),
                        )
                        .changed()
                    {
                        apply_ui_font_size(ctx, self.settings.ui_font_size);
                        changed = true;
                    }
                });

                ui.horizontal(|ui| {
                    ui.label("Размер шрифта редактора:");
                    if ui
                        .add(
                            egui::Slider::new(&mut self.settings.editor_font_size, 10.0..=36.0)
                                .step_by(1.0)
                                .suffix(" pt"),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                });
            });

        if changed {
            if self.settings.hotkey_mods == 0 {
                self.settings.hotkey_mods = 2;
            }
            self.db.save_settings(&self.settings);
            self.hotkey_ctrl
                .update(self.settings.hotkey_mods, self.settings.hotkey_vk);
        }

        self.show_settings_window = open;
    }

    fn handle_editor_autocomplete(
        &mut self,
        ctx: &egui::Context,
        editor_id: egui::Id,
        prev_content: &str,
    ) {
        let typed_char = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Text(t) => {
                    let c = t.chars().next()?;
                    if matches!(c, '`' | 'ё' | 'Ё' | '"' | '\'' | '(' | '[' | '{' | ' ') {
                        Some(c)
                    } else {
                        None
                    }
                }
                _ => None,
            })
        });

        let Some(ch) = typed_char else {
            return;
        };

        // 1. Обрамление выделенного фрагмента (если на прошлом кадре было выделение)
        if let Some(range) = self.last_editor_cursor {
            let [min_c, max_c] = range.sorted();
            if min_c.index < max_c.index {
                let total_chars = prev_content.chars().count();
                let start_idx = min_c.index.min(total_chars);
                let end_idx = max_c.index.min(total_chars);

                let start_byte = prev_content
                    .char_indices()
                    .nth(start_idx)
                    .map(|(b, _)| b)
                    .unwrap_or(prev_content.len());
                let end_byte = prev_content
                    .char_indices()
                    .nth(end_idx)
                    .map(|(b, _)| b)
                    .unwrap_or(prev_content.len());

                let selected_text = &prev_content[start_byte..end_byte];
                let replacement = match ch {
                    '`' | 'ё' | 'Ё' => {
                        if selected_text.contains('\n') {
                            format!("```\n{selected_text}\n```")
                        } else {
                            format!("`{selected_text}`")
                        }
                    }
                    '"' => format!("\"{selected_text}\""),
                    '\'' => format!("'{selected_text}'"),
                    '(' => format!("({selected_text})"),
                    '[' => format!("[{selected_text}]"),
                    '{' => format!("{{{selected_text}}}"),
                    _ => unreachable!(),
                };

                self.edit_content = format!(
                    "{}{}{}",
                    &prev_content[..start_byte],
                    replacement,
                    &prev_content[end_byte..]
                );
                self.is_dirty = true;

                let new_cursor_char_idx = start_idx + replacement.chars().count();
                if let Some(mut state) = egui::TextEdit::load_state(ctx, editor_id) {
                    let ccursor = egui::text::CCursor::new(new_cursor_char_idx);
                    state
                        .cursor
                        .set_char_range(Some(egui::text::CCursorRange::one(ccursor)));
                    state.store(ctx, editor_id);
                }
                self.last_editor_cursor = None;
                return;
            }
        }

        // 2. Автозавершение при обычном вводе (без выделения)
        let Some(state) = egui::TextEdit::load_state(ctx, editor_id) else {
            return;
        };
        let Some(range) = state.cursor.char_range() else {
            return;
        };
        let cursor_char_idx = range.primary.index;
        let cursor_byte = self
            .edit_content
            .char_indices()
            .nth(cursor_char_idx)
            .map(|(b, _)| b)
            .unwrap_or(self.edit_content.len());

        let before = &self.edit_content[..cursor_byte];
        let after = &self.edit_content[cursor_byte..];

        // Тройные кавычки или ёёё (одиночные ` и ё не трогаем)
        let triple_trigger = if before.ends_with("```") {
            Some("```")
        } else if before.ends_with("ёёё") || before.ends_with("ЁЁЁ") {
            Some("ёёё")
        } else {
            None
        };

        if let Some(trig) = triple_trigger {
            let trig_start_byte = cursor_byte - trig.len();
            self.edit_content =
                format!("{}``` ```{}", &self.edit_content[..trig_start_byte], after);
            self.is_dirty = true;

            let mut new_state = state;
            let ccursor = egui::text::CCursor::new(cursor_char_idx);
            new_state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(ccursor)));
            new_state.store(ctx, editor_id);
            return;
        }

        // Автозамена заголовков в русской раскладке: №№№ -> ###, №№ -> ##, № -> # (при вводе пробела)
        if ch == ' ' {
            let heading_trigger = if before.ends_with("№№№ ") {
                Some(("№№№ ", "### "))
            } else if before.ends_with("№№ ") {
                Some(("№№ ", "## "))
            } else if before.ends_with("№ ") {
                Some(("№ ", "# "))
            } else {
                None
            };

            if let Some((trig, repl)) = heading_trigger {
                let trig_start_byte = cursor_byte - trig.len();
                let prefix = &self.edit_content[..trig_start_byte];
                // Срабатывает только если это начало текста или начало новой строки
                if prefix.is_empty() || prefix.ends_with('\n') {
                    self.edit_content = format!("{prefix}{repl}{after}");
                    self.is_dirty = true;

                    let mut new_state = state;
                    let ccursor = egui::text::CCursor::new(cursor_char_idx);
                    new_state
                        .cursor
                        .set_char_range(Some(egui::text::CCursorRange::one(ccursor)));
                    new_state.store(ctx, editor_id);
                    return;
                }
            }
        }

        // Парные скобки и кавычки: "", '', (), [], {}
        let closing_char = match ch {
            '"' => Some('"'),
            '\'' => Some('\''),
            '(' => Some(')'),
            '[' => Some(']'),
            '{' => Some('}'),
            _ => None,
        };

        if let Some(close_ch) = closing_char {
            self.edit_content = format!("{before}{close_ch}{after}");
            self.is_dirty = true;

            let mut new_state = state;
            let ccursor = egui::text::CCursor::new(cursor_char_idx);
            new_state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(ccursor)));
            new_state.store(ctx, editor_id);
        }
    }

    fn detect_slash_command(&self, cursor_char_idx: usize) -> Option<(usize, String)> {
        let cursor_byte = self
            .edit_content
            .char_indices()
            .nth(cursor_char_idx)
            .map(|(b, _)| b)
            .unwrap_or(self.edit_content.len());

        let before = &self.edit_content[..cursor_byte];
        let slash_byte = before.rfind('/')?;

        // Слэш должен быть в начале текста, в начале строки или после пробельного символа
        if slash_byte > 0 {
            let prev_char = before[..slash_byte].chars().last()?;
            if !prev_char.is_whitespace() {
                return None;
            }
        }

        let query = &before[slash_byte + 1..];
        if query.contains(char::is_whitespace) || query.contains('/') || query.contains('\\') {
            return None;
        }

        let slash_char_idx = before[..slash_byte].chars().count();
        Some((slash_char_idx, query.to_lowercase()))
    }

    fn execute_slash_command(
        &mut self,
        ctx: &egui::Context,
        editor_id: egui::Id,
        slash_char_idx: usize,
        cursor_char_idx: usize,
        cmd_id: &str,
        cursor_screen_pos: egui::Pos2,
    ) {
        let start_byte = self
            .edit_content
            .char_indices()
            .nth(slash_char_idx)
            .map(|(b, _)| b)
            .unwrap_or(self.edit_content.len());
        let end_byte = self
            .edit_content
            .char_indices()
            .nth(cursor_char_idx)
            .map(|(b, _)| b)
            .unwrap_or(self.edit_content.len());

        let (replacement, cursor_offset_chars, open_tag_input) = match cmd_id {
            "tag" => ("", 0, true),
            "code" => ("``` ```", 3, false),
            "h1" => ("# ", 2, false),
            "h2" => ("## ", 3, false),
            "h3" => ("### ", 4, false),
            _ => ("", 0, false),
        };

        self.edit_content = format!(
            "{}{}{}",
            &self.edit_content[..start_byte],
            replacement,
            &self.edit_content[end_byte..]
        );
        self.is_dirty = true;
        self.slash_selected_idx = 0;
        self.slash_dismissed_at = None;

        let new_cursor_idx = slash_char_idx + cursor_offset_chars;
        if let Some(mut state) = egui::TextEdit::load_state(ctx, editor_id) {
            let ccursor = egui::text::CCursor::new(new_cursor_idx);
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(ccursor)));
            state.store(ctx, editor_id);
        }

        if open_tag_input {
            ctx.memory_mut(|m| m.surrender_focus(editor_id));
            self.inline_tag_popup_open = true;
            self.inline_tag_input.clear();
            self.inline_tag_focus = true;
            self.inline_tag_pos = cursor_screen_pos;
        }
    }

    fn render_inline_tag_bar(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        editor_id: egui::Id,
    ) {
        if !self.inline_tag_popup_open {
            return;
        }

        let mut submit = false;
        let mut cancel = false;

        egui::Frame::NONE
            .fill(egui::Color32::from_rgb(45, 52, 64))
            .stroke(egui::Stroke::new(
                1.0_f32,
                egui::Color32::from_rgb(95, 155, 225),
            ))
            .corner_radius(egui::CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("🏷 Тег для заметки:");
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut self.inline_tag_input)
                            .desired_width(240.0)
                            .hint_text("Имя или Ветка/Подтег..."),
                    );
                    if self.inline_tag_focus {
                        r.request_focus();
                        self.inline_tag_focus = false;
                    }
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        submit = true;
                    }
                    if ui.small_button("OK").clicked() {
                        submit = true;
                    }
                    if ui.small_button("×").clicked() {
                        cancel = true;
                    }
                });
            });

        ui.add_space(4.0);

        if cancel {
            self.inline_tag_popup_open = false;
            self.inline_tag_input.clear();
            ctx.memory_mut(|m| m.request_focus(editor_id));
        } else if submit {
            let path = self.inline_tag_input.trim().to_string();
            self.inline_tag_popup_open = false;
            self.inline_tag_input.clear();

            if !path.is_empty() {
                if let Ok(Some(tag_id)) = self.db.get_or_create_tag_path(&path) {
                    self.reload_data();
                    if let Some(nid) = self.selected_note_id {
                        self.assign_tag_clean(nid, tag_id);
                        self.reload_data();
                    }
                }
            }

            ctx.memory_mut(|m| m.request_focus(editor_id));
        }
    }
}

fn is_autostart_enabled() -> bool {
    #[cfg(target_os = "windows")]
    {
        if let Ok(out) = Command::new("reg")
            .args([
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                "QuickNotes",
            ])
            .output()
        {
            return out.status.success();
        }
    }
    false
}

fn set_autostart(enable: bool) {
    #[cfg(target_os = "windows")]
    {
        if enable {
            if let Ok(exe) = std::env::current_exe() {
                let exe_str = format!("\"{}\"", exe.display());
                let _ = Command::new("reg")
                    .args([
                        "add",
                        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                        "/v",
                        "QuickNotes",
                        "/t",
                        "REG_SZ",
                        "/d",
                        &exe_str,
                        "/f",
                    ])
                    .output();
            }
        } else {
            let _ = Command::new("reg")
                .args([
                    "delete",
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                    "/v",
                    "QuickNotes",
                    "/f",
                ])
                .output();
        }
    }
}

fn apply_ui_font_size(ctx: &egui::Context, size: f32) {
    let mut style = (*ctx.style()).clone();
    style
        .text_styles
        .insert(egui::TextStyle::Body, egui::FontId::proportional(size));
    style
        .text_styles
        .insert(egui::TextStyle::Button, egui::FontId::proportional(size));
    style.text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::proportional((size - 2.0).max(10.0)),
    );
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::proportional(size + 3.0),
    );
    ctx.set_style(style);
}

impl eframe::App for NotesApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.input(|i| {
            let vp = i.viewport();
            if let (Some(outer), Some(inner)) = (vp.outer_rect, vp.inner_rect) {
                if inner.width() >= 640.0 && inner.height() >= 360.0 {
                    self.last_window_rect =
                        Some(egui::Rect::from_min_size(outer.min, inner.size()));
                }
            }
        });

        let editor_id = egui::Id::new("note_content_editor");

        self.handle_signals(ctx);

        self.handle_zoom(ctx);
        self.render_settings_window(ctx);

        if ctx.input(|i| i.viewport().close_requested()) && !self.is_quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.hide_to_tray();
        }

        // Ctrl + N — быстрое создание новой заметки
        if ctx.input(|i| (i.modifiers.ctrl || i.modifiers.command) && i.key_pressed(egui::Key::N)) {
            self.start_quick_note();
        }

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            let mut keep_editor_focus = false;

            if self.inline_tag_popup_open {
                self.inline_tag_popup_open = false;
                self.inline_tag_input.clear();
                keep_editor_focus = true;
            } else if self.show_settings_window {
                self.show_settings_window = false;
            } else if self.dragging_note_id.is_some() || self.dragging_tag_id.is_some() {
                self.dragging_note_id = None;
                self.dragging_tag_id = None;
            } else if self.confirm_delete_note_id.is_some()
                || self.confirm_delete_tag_id.is_some()
                || self.confirm_detach_tag_id.is_some()
            {
                self.confirm_delete_note_id = None;
                self.confirm_delete_tag_id = None;
                self.confirm_detach_tag_id = None;
            } else if self.new_note_parent.is_some() || self.new_tag_parent.is_some() {
                self.new_note_parent = None;
                self.new_tag_parent = None;
            } else if !self.search_query.is_empty() {
                self.search_query.clear();
            } else if self.selected_note_id.is_some() {
                keep_editor_focus = true;
            }

            if keep_editor_focus && self.selected_note_id.is_some() {
                ctx.memory_mut(|m| m.request_focus(editor_id));
            }
        }

        // ================= ВЕРХНЯЯ ПАНЕЛЬ: ТЕГИ ЗАМЕТКИ =================
        let active_filter_tag = self
            .selected_tag_filter
            .and_then(|tid| self.tags.iter().find(|t| t.id == tid).cloned());

        let mut assigned_tags: Vec<(TagNode, String)> = if self.selected_note_id.is_some() {
            self.tags
                .iter()
                .filter(|t| self.current_note_tags.contains(&t.id))
                .map(|t| (t.clone(), self.get_tag_full_path(t.id)))
                .collect()
        } else {
            Vec::new()
        };
        assigned_tags.sort_by(|a, b| a.1.cmp(&b.1));

        if !assigned_tags.is_empty() {
            egui::TopBottomPanel::top("top_tags_panel")
                .resizable(false)
                .show(ctx, |ui| {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 5.0);

                        ui.label(
                            egui::RichText::new("Теги:")
                                .color(egui::Color32::from_rgb(150, 165, 185)),
                        );
                        for (tag, full_path) in assigned_tags {
                            let is_active_filter = self.selected_tag_filter == Some(tag.id);
                            let is_confirming = self.confirm_detach_tag_id == Some(tag.id);

                            egui::Frame::NONE
                                .fill(if is_active_filter {
                                    egui::Color32::from_rgb(55, 95, 140)
                                } else {
                                    egui::Color32::from_rgb(52, 58, 70)
                                })
                                .stroke(egui::Stroke::new(
                                    1.0_f32,
                                    egui::Color32::from_rgb(80, 90, 110),
                                ))
                                .corner_radius(egui::CornerRadius::same(12))
                                .inner_margin(egui::Margin::symmetric(8, 2))
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;

                                    let name_btn = egui::Button::new(
                                        egui::RichText::new(&full_path)
                                            .color(egui::Color32::from_rgb(220, 230, 242)),
                                    )
                                    .frame(false);

                                    if ui
                                        .add(name_btn)
                                        .on_hover_text("Клик — фильтровать по этому тегу")
                                        .clicked()
                                    {
                                        if is_active_filter {
                                            self.apply_tag_filter(None);
                                        } else {
                                            self.apply_tag_filter(Some(tag.id));
                                        }
                                    }

                                    let detach_btn = if is_confirming {
                                        egui::Button::new(
                                            egui::RichText::new("×?")
                                                .color(egui::Color32::WHITE)
                                                .strong(),
                                        )
                                        .fill(egui::Color32::from_rgb(190, 45, 45))
                                        .corner_radius(egui::CornerRadius::same(8))
                                        .small()
                                    } else {
                                        egui::Button::new(
                                            egui::RichText::new("×")
                                                .color(egui::Color32::from_rgb(175, 185, 200)),
                                        )
                                        .frame(false)
                                        .small()
                                    };

                                    let detach_resp = ui
                                        .add(detach_btn)
                                        .on_hover_text("Отвязать тег от этой заметки");

                                    if is_confirming {
                                        if !detach_resp.has_focus() {
                                            detach_resp.request_focus();
                                        }
                                        if detach_resp.clicked() {
                                            if let Some(nid) = self.selected_note_id {
                                                let _ = self.db.toggle_note_tag(nid, tag.id);
                                            }
                                            self.confirm_detach_tag_id = None;
                                            self.reload_data();
                                            self.ensure_matching_note_selected();
                                        } else if detach_resp.lost_focus()
                                            || ctx.input(|i| {
                                                i.pointer.any_click() && !detach_resp.hovered()
                                            })
                                        {
                                            self.confirm_detach_tag_id = None;
                                        }
                                    } else if detach_resp.clicked() {
                                        self.confirm_detach_tag_id = Some(tag.id);
                                        detach_resp.request_focus();
                                    }
                                });
                        }
                    });
                    ui.add_space(4.0);
                });
        }

        // ================= НИЖНЯЯ ПАНЕЛЬ: ПОИСК И НАСТРОЙКИ =================
        egui::TopBottomPanel::bottom("bottom_search_panel")
            .exact_height(36.0)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label("🔍 Поиск:");
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.search_query)
                            .desired_width(240.0)
                            .hint_text("Фильтр по заголовкам и тексту..."),
                    );
                    if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::F)) {
                        resp.request_focus();
                    }
                    let mut search_changed = resp.changed();
                    if !self.search_query.is_empty() && ui.button("✖").clicked() {
                        self.search_query.clear();
                        search_changed = true;
                    }
                    if search_changed {
                        self.ensure_matching_note_selected();
                    }

                    if let Some(t) = active_filter_tag {
                        let filter_path = self.get_tag_full_path(t.id);
                        ui.separator();
                        ui.label(
                            egui::RichText::new("Фильтр:")
                                .color(egui::Color32::from_rgb(150, 165, 185)),
                        );
                        let chip = egui::Button::new(
                            egui::RichText::new(format!("#{}  ×", filter_path))
                                .color(egui::Color32::from_rgb(165, 215, 255))
                                .strong(),
                        )
                        .fill(egui::Color32::from_rgb(45, 75, 110))
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            egui::Color32::from_rgb(85, 140, 200),
                        ))
                        .corner_radius(egui::CornerRadius::same(12));

                        if ui
                            .add(chip)
                            .on_hover_text("Сбросить фильтр по тегу")
                            .clicked()
                        {
                            self.apply_tag_filter(None);
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button("⚙ Настройки")
                            .on_hover_text("Настроить горячую клавишу и размер шрифтов")
                            .clicked()
                        {
                            self.show_settings_window = !self.show_settings_window;
                        }

                        ui.separator();

                        let pin_btn = if self.settings.always_on_top {
                            egui::Button::new(
                                egui::RichText::new("📌 Поверх окон")
                                    .color(egui::Color32::from_rgb(255, 220, 120))
                                    .strong(),
                            )
                            .fill(egui::Color32::from_rgb(75, 65, 35))
                        } else {
                            egui::Button::new("📌 Поверх окон")
                        };

                        if ui
                            .add(pin_btn)
                            .on_hover_text("Закрепить окно поверх всех остальных окон")
                            .clicked()
                        {
                            self.settings.always_on_top = !self.settings.always_on_top;
                            self.db.save_settings(&self.settings);
                            let level = if self.settings.always_on_top {
                                egui::WindowLevel::AlwaysOnTop
                            } else {
                                egui::WindowLevel::Normal
                            };
                            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
                        }

                        ui.separator();
                        ui.label(format!(
                            "Вызов: {} | Текст: {:.0}pt",
                            format_hotkey(self.settings.hotkey_mods, self.settings.hotkey_vk),
                            self.settings.editor_font_size
                        ));
                    });
                });
            });

        // ================= ЛЕВАЯ ПАНЕЛЬ: ДЕРЕВО ЗАМЕТОК =================
        egui::SidePanel::left("left_notes_tree")
            .default_width(240.0)
            .resizable(true)
            .show(ctx, |ui| {
                let header_resp = ui.horizontal(|ui| {
                    ui.heading("Темы");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button("+ Корень")
                            .on_hover_text("Создать корневую тему (или Ctrl+N для быстрой подтемы)")
                            .clicked()
                        {
                            self.new_note_parent = Some(None);
                            self.new_note_name.clear();
                            self.focus_new_note = true;
                        }
                    });
                });

                // Зона сброса на заголовок «Темы» — перенос ветки в корень дерева
                if let Some(drag_id) = self.dragging_note_id {
                    let over_header = ui.rect_contains_pointer(header_resp.response.rect);
                    if over_header {
                        ui.painter().rect_stroke(
                            header_resp.response.rect.expand(2.0),
                            4.0,
                            egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(110, 220, 140)),
                            egui::StrokeKind::Inside,
                        );
                        if ctx.input(|i| i.pointer.any_released()) {
                            let _ = self.db.move_note(drag_id, None);
                            self.dragging_note_id = None;
                            self.reload_data();
                        }
                    }
                }

                ui.separator();

                let visible_ids = self.compute_visible_notes();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    self.render_note_tree(ui, ctx, None, &visible_ids);
                });

                if self.dragging_note_id.is_some() && ctx.input(|i| i.pointer.any_released()) {
                    self.dragging_note_id = None;
                }
            });

        // ================= ПРАВАЯ ПАНЕЛЬ: ДЕРЕВО ТЕГОВ =================
        egui::SidePanel::right("right_tags_tree")
            .default_width(210.0)
            .resizable(true)
            .show(ctx, |ui| {
                let header_resp = ui.horizontal(|ui| {
                    ui.heading("Теги");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("+ Тег").clicked() {
                            self.new_tag_parent = Some(None);
                            self.new_tag_name.clear();
                            self.focus_new_tag = true;
                        }
                    });
                });

                if let Some(drag_id) = self.dragging_tag_id {
                    if ui.rect_contains_pointer(header_resp.response.rect) {
                        ui.painter().rect_stroke(
                            header_resp.response.rect.expand(2.0),
                            4.0,
                            egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(110, 220, 140)),
                            egui::StrokeKind::Inside,
                        );
                        if ctx.input(|i| i.pointer.any_released()) {
                            let _ = self.db.move_tag(drag_id, None);
                            self.dragging_tag_id = None;
                            self.reload_data();
                        }
                    }
                }

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let is_empty = self.tag_search_query.is_empty();
                    ui.add(
                        egui::TextEdit::singleline(&mut self.tag_search_query)
                            .desired_width(ui.available_width() - if is_empty { 4.0 } else { 26.0 })
                            .hint_text("Поиск тега..."),
                    );
                    if !is_empty && ui.small_button("✖").clicked() {
                        self.tag_search_query.clear();
                    }
                });

                ui.separator();

                let visible_tags = self.compute_visible_tags();
                egui::ScrollArea::vertical()
                    .id_salt("tags_scroll_area")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.render_tag_tree(ui, ctx, None, visible_tags.as_ref());
                    });

                if self.dragging_tag_id.is_some() && ctx.input(|i| i.pointer.any_released()) {
                    self.dragging_tag_id = None;
                }
            });

        // ================= ЦЕНТРАЛЬНАЯ ПАНЕЛЬ: РЕДАКТОР =================
        let editor_frame =
            egui::Frame::central_panel(&ctx.style()).fill(egui::Color32::from_rgb(38, 41, 48));

        egui::CentralPanel::default()
            .frame(editor_frame)
            .show(ctx, |ui| {
                if self.selected_note_id.is_some() {
                    self.render_inline_tag_bar(ui, ctx, editor_id);

                    let title_resp = ui.add(
                        egui::TextEdit::singleline(&mut self.edit_title)
                            .font(egui::FontId::proportional(self.settings.ui_font_size + 3.0))
                            .text_color(egui::Color32::from_rgb(235, 238, 245))
                            .desired_width(ui.available_width()),
                    );
                    if title_resp.changed() {
                        self.is_dirty = true;
                        self.last_edit_time = Some(std::time::Instant::now());
                    }
                    ui.separator();

                    let font_size = self.settings.editor_font_size;
                    let highlighter = &self.highlighter;
                    let mut layouter = move |ui: &egui::Ui, string: &str, wrap_width: f32| {
                        let mut layout_job = highlighter.highlight(string, font_size);
                        layout_job.wrap.max_width = wrap_width;
                        ui.fonts(|f| f.layout_job(layout_job))
                    };

                    let prev_content = self.edit_content.clone();
                    let editor_id = egui::Id::new("note_content_editor");

                    // 1. Проверяем, активно ли меню слеш-команд ДО отрисовки TextEdit,
                    // чтобы перехватить стрелки и Enter до того, как TextEdit вставит перевод строки
                    let pre_slash = if !self.inline_tag_popup_open {
                        self.last_editor_cursor.and_then(|range| {
                            let [min_c, max_c] = range.sorted();
                            if min_c.index == max_c.index {
                                self.detect_slash_command(min_c.index)
                                    .filter(|(s_idx, _)| self.slash_dismissed_at != Some(*s_idx))
                                    .map(|(s_idx, q)| (s_idx, min_c.index, q))
                            } else {
                                None
                            }
                        })
                    } else {
                        None
                    };

                    let all_commands = [
                        (
                            "tag",
                            "/tag",
                            "Добавить и привязать тег (поддерживает / и \\)",
                        ),
                        ("code", "/code", "Вставить блок кода ``` ```"),
                        ("h1", "/h1", "Заголовок 1-го уровня (#)"),
                        ("h2", "/h2", "Заголовок 2-го уровня (##)"),
                        ("h3", "/h3", "Заголовок 3-го уровня (###)"),
                    ];

                    let mut kb_chosen_cmd: Option<(usize, usize, &'static str)> = None;

                    if let Some((slash_char_idx, cursor_char_idx, ref query)) = pre_slash {
                        let matched: Vec<_> = all_commands
                            .iter()
                            .filter(|(id, _, _)| {
                                query.is_empty()
                                    || id.starts_with(query)
                                    || (query == "тег" && *id == "tag")
                            })
                            .copied()
                            .collect();

                        if !matched.is_empty() {
                            if self.slash_selected_idx >= matched.len() {
                                self.slash_selected_idx = 0;
                            }

                            let (up, down, enter_or_tab, esc) = ctx.input_mut(|i| {
                                let u = i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
                                let d = i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
                                let e = i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                                    || i.consume_key(egui::Modifiers::NONE, egui::Key::Tab);
                                let esc = i.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
                                (u, d, e, esc)
                            });

                            if esc {
                                self.slash_dismissed_at = Some(slash_char_idx);
                            } else {
                                if up {
                                    self.slash_selected_idx = if self.slash_selected_idx == 0 {
                                        matched.len() - 1
                                    } else {
                                        self.slash_selected_idx - 1
                                    };
                                }
                                if down {
                                    self.slash_selected_idx =
                                        (self.slash_selected_idx + 1) % matched.len();
                                }
                                if enter_or_tab {
                                    kb_chosen_cmd = Some((
                                        slash_char_idx,
                                        cursor_char_idx,
                                        matched[self.slash_selected_idx].0,
                                    ));
                                }
                            }
                        }
                    }

                    let lock_editor_focus = !self.inline_tag_popup_open;
                    let visible_height = ui.available_height().max(60.0);
                    let need_scroll = self.scroll_to_cursor;
                    self.scroll_to_cursor = false;

                    let editor_changed = egui::ScrollArea::vertical()
                        .id_salt("note_editor_scroll")
                        .show(ui, |ui| {
                            let editor = egui::TextEdit::multiline(&mut self.edit_content)
                                .id(editor_id)
                                .interactive(!self.inline_tag_popup_open)
                                .desired_width(f32::INFINITY)
                                .desired_rows(20)
                                .lock_focus(lock_editor_focus)
                                .frame(false)
                                .layouter(&mut layouter);

                            let output = editor.show(ui);

                            let changed = output.response.changed();

                            if let Some(range) = output.cursor_range {
                                let cursor_rect = output.galley.pos_from_cursor(&range.primary);
                                let screen_pos = output.galley_pos
                                    + cursor_rect.left_bottom().to_vec2()
                                    + egui::vec2(0.0, 4.0);
                                self.last_cursor_screen_pos = Some(screen_pos);

                                if need_scroll {
                                    let target_rect = cursor_rect
                                        .translate(output.galley_pos.to_vec2())
                                        .expand(8.0);
                                    ui.scroll_to_rect(target_rect, None);
                                }
                            }

                            // Обработка PageUp / PageDown (поддерживает и выделение с Shift)
                            if output.response.has_focus() && !self.inline_tag_popup_open {
                                let (page_up, page_down, shift) = ctx.input_mut(|i| {
                                    let pu = i.key_pressed(egui::Key::PageUp);
                                    let pd = i.key_pressed(egui::Key::PageDown);
                                    let sh = i.modifiers.shift;
                                    (pu, pd, sh)
                                });

                                if (page_up || page_down) && !changed {
                                    if let Some(range) = output.cursor_range {
                                        let cur_rect =
                                            output.galley.pos_from_cursor(&range.primary);
                                        let step = (visible_height - 24.0).max(40.0);
                                        let delta_y = if page_up { -step } else { step };
                                        let target_pos = egui::vec2(
                                            cur_rect.center().x,
                                            (cur_rect.center().y + delta_y)
                                                .clamp(0.0, output.galley.size().y),
                                        );

                                        let new_cursor = output.galley.cursor_from_pos(target_pos);
                                        let new_ccursor = new_cursor.ccursor;

                                        let new_range = if shift {
                                            egui::text::CCursorRange::two(
                                                range.secondary.ccursor,
                                                new_ccursor,
                                            )
                                        } else {
                                            egui::text::CCursorRange::one(new_ccursor)
                                        };

                                        if let Some(mut state) =
                                            egui::TextEdit::load_state(ctx, editor_id)
                                        {
                                            state.cursor.set_char_range(Some(new_range));
                                            state.store(ctx, editor_id);
                                        }
                                        self.last_editor_cursor = Some(new_range);
                                        self.scroll_to_cursor = true;
                                        ctx.request_repaint();
                                    }
                                }
                            }

                            if !changed && output.response.has_focus() {
                                self.last_editor_cursor =
                                    output.cursor_range.map(|r| r.as_ccursor_range());
                            }

                            changed
                        })
                        .inner;

                    if editor_changed {
                        self.is_dirty = true;
                        self.last_edit_time = Some(std::time::Instant::now());
                        self.slash_dismissed_at = None;
                        self.handle_editor_autocomplete(ctx, editor_id, &prev_content);
                        if let Some(updated_state) = egui::TextEdit::load_state(ctx, editor_id) {
                            self.last_editor_cursor = updated_state.cursor.char_range();
                        }
                    }

                    // Автосохранение через 1 секунду паузы в наборе текста или при потере фокуса окном (клик в трей)
                    if self.is_dirty {
                        let lost_window_focus =
                            ctx.input(|i| !i.viewport().focused.unwrap_or(true));
                        let idle_elapsed = self
                            .last_edit_time
                            .map(|t| t.elapsed() >= std::time::Duration::from_secs(1))
                            .unwrap_or(false);

                        if lost_window_focus || idle_elapsed {
                            self.save_current_if_dirty();
                            self.last_edit_time = None;
                        } else {
                            ctx.request_repaint_after(std::time::Duration::from_millis(500));
                        }
                    }

                    // Выполняем команду, если она была выбрана с клавиатуры (Enter / Tab)
                    if let Some((s_idx, c_idx, cmd_id)) = kb_chosen_cmd {
                        let screen_rect = ctx.screen_rect();
                        let raw_pos = self
                            .last_cursor_screen_pos
                            .unwrap_or_else(|| ui.min_rect().left_top() + egui::vec2(24.0, 60.0));
                        let popup_pos = egui::pos2(
                            raw_pos
                                .x
                                .min(screen_rect.right() - 280.0)
                                .max(screen_rect.left() + 8.0),
                            raw_pos
                                .y
                                .min(screen_rect.bottom() - 160.0)
                                .max(screen_rect.top() + 8.0),
                        );
                        self.execute_slash_command(ctx, editor_id, s_idx, c_idx, cmd_id, popup_pos);
                    }

                    // Отрисовка всплывающего меню слеш-команд и обработка клика мышью
                    let active_slash = if !self.inline_tag_popup_open {
                        self.last_editor_cursor.and_then(|range| {
                            let [min_c, max_c] = range.sorted();
                            if min_c.index == max_c.index {
                                self.detect_slash_command(min_c.index)
                                    .filter(|(s_idx, _)| self.slash_dismissed_at != Some(*s_idx))
                                    .map(|(s_idx, q)| (s_idx, min_c.index, q))
                            } else {
                                None
                            }
                        })
                    } else {
                        None
                    };

                    if let Some((slash_char_idx, cursor_char_idx, query)) = active_slash {
                        let matched: Vec<_> = all_commands
                            .iter()
                            .filter(|(id, _, _)| {
                                query.is_empty()
                                    || id.starts_with(&query)
                                    || (query == "тег" && *id == "tag")
                            })
                            .copied()
                            .collect();

                        if !matched.is_empty() {
                            if self.slash_selected_idx >= matched.len() {
                                self.slash_selected_idx = 0;
                            }

                            let screen_rect = ctx.screen_rect();
                            let raw_pos = self.last_cursor_screen_pos.unwrap_or_else(|| {
                                ui.min_rect().left_top() + egui::vec2(24.0, 60.0)
                            });
                            let popup_pos = egui::pos2(
                                raw_pos
                                    .x
                                    .min(screen_rect.right() - 280.0)
                                    .max(screen_rect.left() + 8.0),
                                raw_pos
                                    .y
                                    .min(screen_rect.bottom() - 160.0)
                                    .max(screen_rect.top() + 8.0),
                            );

                            let mut mouse_chosen_cmd: Option<&str> = None;

                            egui::Area::new(egui::Id::new("slash_commands_menu"))
                                .order(egui::Order::Foreground)
                                .fixed_pos(popup_pos)
                                .show(ctx, |ui| {
                                    egui::Frame::popup(ui.style())
                                        .fill(egui::Color32::from_rgb(42, 47, 56))
                                        .stroke(egui::Stroke::new(
                                            1.0_f32,
                                            egui::Color32::from_rgb(85, 100, 125),
                                        ))
                                        .inner_margin(egui::Margin::same(6))
                                        .show(ui, |ui| {
                                            ui.set_min_width(250.0);
                                            for (idx, (cmd_id, label, desc)) in
                                                matched.iter().enumerate()
                                            {
                                                let is_sel = idx == self.slash_selected_idx;
                                                let text = egui::RichText::new(format!(
                                                    "{:<7} — {}",
                                                    label, desc
                                                ))
                                                .color(if is_sel {
                                                    egui::Color32::from_rgb(150, 210, 255)
                                                } else {
                                                    egui::Color32::from_rgb(215, 222, 232)
                                                });

                                                let resp = ui.selectable_label(is_sel, text);
                                                if resp.hovered() {
                                                    self.slash_selected_idx = idx;
                                                }
                                                if resp.clicked() {
                                                    mouse_chosen_cmd = Some(cmd_id);
                                                }
                                            }
                                        });
                                });

                            if let Some(cmd_id) = mouse_chosen_cmd {
                                self.execute_slash_command(
                                    ctx,
                                    editor_id,
                                    slash_char_idx,
                                    cursor_char_idx,
                                    cmd_id,
                                    popup_pos,
                                );
                            }
                        }
                    }

                    if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::S)) {
                        self.save_current_if_dirty();
                    }
                } else {
                    ui.centered_and_justified(|ui| {
                        ui.label("Выберите тему слева или создайте новую (+ Корень)");
                    });
                }
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_current_if_dirty();
        self.save_window_geometry();
    }
}
