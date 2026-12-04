//! The extra windows: Options, Server settings, Connected users, About, Help and small prompts.

use crate::app::{ScanApp, ServerTab, VERSION};
use crate::export;
use crate::i18n::{tr, LANGUAGES};
use crate::model::*;
use crate::scanner;
use crate::ui_kit::*;
use egui::{Frame, RichText, Stroke};
use std::sync::{Arc, Mutex};

#[derive(PartialEq, Clone, Copy)]
pub enum PendingLog {
    Server,
    Options,
}

pub fn show(app: &mut ScanApp, ctx: &egui::Context) {
    let lang = app.server.language.clone();
    let t = |s: &'static str| tr(&lang, s);

    if app.show_options {
        let mut open = true;
        let mut apply = false;
        let mut close = false;
        egui::Window::new(t("Options")).open(&mut open).collapsible(false).resizable(false).default_width(470.0).show(ctx, |ui| {
            let format = app.profiles[app.cur].format;
            let o = &mut app.options_edit;
            section_title(ui, t("Preview"));
            grid(ui, "opt-prev", |ui| {
                ui.label(t("Preview DPI"));
                egui::ComboBox::from_id_salt("pdpi").selected_text(format!("{} dpi", o.preview_dpi)).show_ui(ui, |ui| {
                    for d in PREVIEW_DPIS {
                        ui.selectable_value(&mut o.preview_dpi, d, format!("{d} dpi"));
                    }
                });
                ui.end_row();
            });
            ui.separator();
            section_title(ui, t("File name"));
            grid(ui, "opt-name", |ui| {
                ui.label(t("File name"));
                ui.text_edit_singleline(&mut o.file_name);
                ui.end_row();
                ui.checkbox(&mut o.date_time, t("Date time"));
                ui.add_enabled(o.date_time, egui::TextEdit::singleline(&mut o.date_format))
                    .on_hover_text("%Y year, %m month, %d day, %H hour, %M minute, %S second");
                ui.end_row();
                ui.checkbox(&mut o.username_prefix, t("Prefix username"));
                ui.checkbox(&mut o.auto_number, t("Auto number"));
                ui.end_row();
            });
            ui.label(RichText::new(format!("Example: {}", export::file_name(o, format, o.next_number))).color(MUTED).size(12.0));
            ui.separator();
            section_title(ui, t("Compression"));
            grid(ui, "opt-comp", |ui| {
                ui.label(t("JPEG quality"));
                ui.add(egui::Slider::new(&mut o.jpeg_quality, 1..=100));
                ui.end_row();
                ui.label(t("TIFF files"));
                egui::ComboBox::from_id_salt("tifc").selected_text(o.tif_compression.label()).show_ui(ui, |ui| {
                    for c in TiffCompression::ALL {
                        ui.selectable_value(&mut o.tif_compression, c, c.label());
                    }
                });
                ui.end_row();
                ui.label(t("PDF files"));
                egui::ComboBox::from_id_salt("pdfc").selected_text(o.pdf_compression.label()).show_ui(ui, |ui| {
                    for c in [PdfCompression::Jpeg, PdfCompression::Zip] {
                        ui.selectable_value(&mut o.pdf_compression, c, c.label());
                    }
                });
                ui.end_row();
            });
            ui.separator();
            section_title(ui, t("Scanner driver"));
            let mut want_log = false;
            {
                let p = &mut app.profiles[app.cur];
                grid(ui, "opt-eng", |ui| {
                    ui.label(t("Scan engine"));
                    combo(ui, "opt-engine", &mut p.scan_engine, &SCAN_ENGINES.map(|s| s.to_string()));
                    ui.end_row();
                });
            }
            ui.label(
                RichText::new("The scan engine picks one of several scanning engines. If a scanner misbehaves or is slow, try another one.")
                    .color(MUTED)
                    .size(12.0),
            );
            ui.add_space(4.0);
            egui::Grid::new("opt-flags").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                ui.checkbox(&mut o.top_most_server, t("Top most (server)"));
                ui.checkbox(&mut o.top_most_local, t("Top most (scanner UI local)"));
                ui.end_row();
                let before = o.logging;
                ui.checkbox(&mut o.logging, t("Logging"));
                if o.logging && !before {
                    o.logging = false;
                    want_log = true;
                }
                ui.checkbox(&mut o.close_when_saved, t("Close when saved"));
                ui.end_row();
                ui.checkbox(&mut o.ask_for_pages_driver, t("Ask for more pages (scanner driver)"));
                ui.end_row();
                ui.checkbox(&mut o.show_test_scanner, t("Show the test scanner"));
                ui.end_row();
            });
            if want_log {
                app.pending_log = Some(PendingLog::Options);
            }
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(t("Close")).clicked() {
                    close = true;
                }
                if ui.add(primary_button(t("Apply"))).clicked() {
                    apply = true;
                }
            });
        });
        if apply {
            app.options = app.options_edit.clone();
            if crate::scanner::show_test() != app.options.show_test_scanner {
                crate::scanner::set_show_test(app.options.show_test_scanner);
                app.refresh_scanners(ctx);
            }
            match save_options(&app.options) {
                Ok(()) => app.set_status("Options saved.", 1),
                Err(_) => app.set_status("Failed to save configuration.", 2),
            }
        }
        if close || !open {
            app.show_options = false;
        }
    }

    if app.show_server {
        let mut open = true;
        let mut ok = false;
        let mut cancel = false;
        egui::Window::new(t("Server settings")).open(&mut open).collapsible(false).resizable(false).default_width(480.0).show(ctx, |ui| {
            ui.horizontal(|ui| {
                for (tab, label) in [
                    (ServerTab::General, t("General")),
                    (ServerTab::Advanced, t("Advanced Settings")),
                    (ServerTab::Language, t("Language")),
                ] {
                    if ui.selectable_label(app.server_tab == tab, label).clicked() {
                        app.server_tab = tab;
                    }
                }
            });
            ui.separator();
            let mut want_log = false;
            let s = &mut app.server_edit;
            match app.server_tab {
                ServerTab::General => {
                    toggle_row(ui, t("Dynamic scanner redirection"), &mut s.enabled);
                    ui.label(RichText::new("While this is on, newly connected scanners show up by themselves.").color(MUTED).size(12.0));
                    ui.add_space(6.0);
                    ui.add_enabled_ui(s.enabled, |ui| {
                        ui.radio_value(&mut s.prox_usage, 1, t("Use client scanners only"));
                        ui.radio_value(&mut s.prox_usage, 2, t("Use both server and client scanners"));
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(t("Client computer:"));
                            ui.add(egui::TextEdit::singleline(&mut s.client_address).hint_text(t("Remote Desktop client")).desired_width(170.0));
                            ui.label(t("Port"));
                            ui.add(egui::DragValue::new(&mut s.client_port).range(1024..=65535));
                        });
                        ui.label(
                            RichText::new("Start ScanBridge with --client on the computer the scanner is plugged into. Leave the name empty to use the computer this Remote Desktop session comes from.")
                                .color(MUTED)
                                .size(12.0),
                        );
                    });
                    ui.add_space(6.0);
                    let mut notify = !s.dont_show_client_warning;
                    toggle_row(ui, t("Notify users to install new client"), &mut notify);
                    s.dont_show_client_warning = !notify;
                    let mut log = s.do_log;
                    toggle_row(ui, t("Enable logging"), &mut log);
                    if log && !s.do_log {
                        want_log = true;
                    } else {
                        s.do_log = log;
                    }
                }
                ServerTab::Advanced => {
                    toggle_row(ui, t("Raw image transfer"), &mut s.client.raw_communication_only);
                    toggle_row(ui, t("Bundled memory transfer"), &mut s.client.bundled_memory_transfer);
                    ui.add_enabled_ui(!s.client.raw_communication_only, |ui| {
                        toggle_row(ui, t("Allow lossy compression (jpeg)"), &mut s.client.allow_lossy_compression);
                        ui.add_enabled_ui(s.client.allow_lossy_compression, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(t("JPEG quality level:"));
                                ui.add(egui::Slider::new(&mut s.client.jpeg_compression_level, 1..=100));
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.label(t("ZIP compression level:"));
                            ui.add(egui::Slider::new(&mut s.client.zip_compression_level, 0..=9));
                        });
                    });
                    toggle_row(ui, t("Dynamic channels"), &mut s.use_dynamic_channels);
                }
                ServerTab::Language => {
                    ui.label(RichText::new("Choose the language for this program. The setting is applied for all users.").color(MUTED));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(t("Select Language:"));
                        let name = LANGUAGES.iter().find(|l| l.0 == s.language).map(|l| l.1).unwrap_or("English");
                        egui::ComboBox::from_id_salt("lang").selected_text(name).show_ui(ui, |ui| {
                            for (code, n) in LANGUAGES {
                                ui.selectable_value(&mut s.language, code.to_string(), n);
                            }
                        });
                    });
                }
            }
            if want_log {
                app.pending_log = Some(PendingLog::Server);
            }
            ui.add_space(8.0);
            ui.label(RichText::new("This setting will apply to all users on this server.").color(MUTED).size(12.0));
            ui.add_space(6.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(t("Cancel")).clicked() {
                    cancel = true;
                }
                if ui.add(primary_button(t("OK"))).clicked() {
                    ok = true;
                }
            });
        });
        if ok {
            app.server = app.server_edit.clone();
            app.refresh_scanners(ctx);
            match save_server(&app.server) {
                Ok(()) => app.set_status("Server settings saved.", 1),
                Err(_) => app.message = Some((t("Server settings").into(), "Failed to save configuration.".into())),
            }
            app.show_server = false;
        }
        if cancel || !open {
            app.show_server = false;
        }
    }

    if app.show_users {
        let mut open = true;
        let mut refresh = false;
        egui::Window::new(t("Connected users")).open(&mut open).collapsible(false).default_width(540.0).show(ctx, |ui| {
            let remote = app.sessions.iter().filter(|s| s.remote).count();
            ui.horizontal(|ui| {
                ui.label(format!("Currently connected users: {}", app.sessions.len()));
                ui.separator();
                ui.label(format!("Remote desktop sessions: {remote}"));
            });
            ui.add_space(6.0);
            Frame::new().stroke(Stroke::new(1.0, BORDER)).corner_radius(6).inner_margin(8).show(ui, |ui| {
                egui::Grid::new("users").striped(true).num_columns(5).spacing([18.0, 6.0]).min_col_width(60.0).show(ui, |ui| {
                    for h in ["User", "Session", "State", "Logon time", "Remote"] {
                        ui.label(RichText::new(h).strong());
                    }
                    ui.end_row();
                    for s in &app.sessions {
                        ui.label(&s.user);
                        ui.label(&s.session);
                        ui.label(&s.state);
                        ui.label(&s.logon);
                        ui.label(if s.remote { "Yes" } else { "No" });
                        ui.end_row();
                    }
                });
                if app.sessions.is_empty() {
                    ui.label(RichText::new("No sessions found.").color(MUTED));
                }
            });
            ui.add_space(6.0);
            if ui.button(t("Refresh")).clicked() {
                refresh = true;
            }
        });
        if refresh {
            app.sessions = scanner::connected_sessions();
        }
        if !open {
            app.show_users = false;
        }
    }

    if app.show_about {
        let mut open = true;
        egui::Window::new(t("About")).open(&mut open).collapsible(false).resizable(false).default_width(360.0).show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                scanner_glyph(ui, 64.0);
                ui.label(RichText::new("ScanBridge").size(22.0).strong());
                ui.label(RichText::new(format!("Version: {VERSION}")).color(MUTED));
                ui.add_space(8.0);
                ui.label("Scan documents on this computer or inside a remote desktop session, then save them as PDF, TIFF or pictures.");
                ui.add_space(6.0);
                ui.label(RichText::new("Free to use: no license, trial or registration.").color(GOOD));
            });
        });
        if !open {
            app.show_about = false;
        }
    }

    if app.show_install {
        let mut open = true;
        let finished = app.install_job.as_ref().and_then(|j| j.lock().unwrap().take());
        if let Some(r) = finished {
            app.install_job = None;
            app.message = Some((t("Install").into(), r.unwrap_or_else(|e| e)));
        }
        let busy = app.install_job.is_some();
        let mut start: Option<Option<crate::install::Role>> = None;
        egui::Window::new(t("Install on this computer")).open(&mut open).collapsible(false).resizable(false).default_width(470.0).show(ctx, |ui| {
            ui.label("The same program is the server and the client. Install it once on each computer:");
            ui.add_space(6.0);
            card(ui, |ui| {
                ui.label(RichText::new(t("Server")).strong().color(INK));
                ui.label(
                    RichText::new("On the remote desktop computer (the terminal server) that people connect to. Everyone who signs in there finds ScanBridge in the Start menu.")
                        .color(MUTED),
                );
                if ui.add_enabled(!busy, primary_button(t("Install as server"))).clicked() {
                    start = Some(Some(crate::install::Role::Server));
                }
            });
            ui.add_space(6.0);
            card(ui, |ui| {
                ui.label(RichText::new(t("Client")).strong().color(INK));
                ui.label(
                    RichText::new(format!(
                        "On each computer that has a scanner plugged in. It starts by itself, shares the scanner, and the firewall lets the server reach it on port {}.",
                        app.server.client_port
                    ))
                    .color(MUTED),
                );
                if ui.add_enabled(!busy, primary_button(t("Install as client"))).clicked() {
                    start = Some(Some(crate::install::Role::Client));
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(!busy, egui::Button::new(t("Remove from this computer"))).clicked() {
                    start = Some(None);
                }
                if busy {
                    ui.spinner();
                    ui.label(RichText::new(t("Working... answer Yes if Windows asks for permission.")).color(MUTED));
                }
            });
        });
        if let Some(role) = start {
            let slot = Arc::new(Mutex::new(None));
            app.install_job = Some(slot.clone());
            let port = app.server.client_port;
            let ctx2 = ctx.clone();
            std::thread::spawn(move || {
                let r = match role {
                    Some(role) => crate::install::install(role, port),
                    None => crate::install::uninstall(),
                };
                *slot.lock().unwrap() = Some(r);
                ctx2.request_repaint();
            });
        }
        if app.install_job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
        }
        if !open && !busy {
            app.show_install = false;
        }
    }

    if app.show_help {
        let mut open = true;
        egui::Window::new(t("Help")).open(&mut open).collapsible(false).default_width(460.0).show(ctx, |ui| {
            for (head, body) in [
                ("1. Pick a scanner", "Choose your scanner under Scanner Options. The test scanner makes a sample page so you can try everything without hardware. Click ⟳ after plugging a scanner in."),
                ("2. Preview and choose a region", "Click Preview for a quick low-resolution scan. Drag on the preview to keep only part of the page; Restore selection goes back to the whole page."),
                ("3. Scan", "Set resolution, color mode, size, brightness and contrast, then click Scan. With the document feeder you can scan several sheets, and both sides with Duplex."),
                ("4. Save", "Save writes the pages to the save location with a name built in Tools → Options. PDF and TIFF keep all pages in one file."),
                ("Profiles", "Keep sets of settings as profiles with the + button next to the profile list."),
                ("Installing", "Open Tools → Install on this computer. Choose Install as server on the remote desktop computer, and Install as client on each computer with a scanner. Then connect with Remote Desktop: the client's scanners appear in the scanner list."),
            ] {
                ui.label(RichText::new(head).strong());
                ui.label(body);
                ui.add_space(6.0);
            }
        });
        if !open {
            app.show_help = false;
        }
    }

    if let Some(mut name) = app.new_profile.take() {
        let mut keep = true;
        egui::Modal::new(egui::Id::unique("new-profile")).show(ctx, |ui| {
            ui.set_width(320.0);
            ui.label(RichText::new(t("New Profile...")).size(16.0).strong());
            ui.add_space(6.0);
            ui.text_edit_singleline(&mut name).request_focus();
            if !app.new_profile_error.is_empty() {
                ui.label(RichText::new(&app.new_profile_error).color(BAD));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.add(primary_button(t("OK"))).clicked() || enter {
                    let n = name.trim().to_string();
                    if !valid_profile_name(&n) {
                        app.new_profile_error = "Profile name is invalid.".into();
                    } else if app.profiles.iter().any(|p| p.profile_name.eq_ignore_ascii_case(&n)) {
                        app.new_profile_error = "Profile name already exists.".into();
                    } else {
                        let mut p = app.profiles[app.cur].clone();
                        p.profile_name = n.clone();
                        app.profiles.push(p);
                        app.cur = app.profiles.len() - 1;
                        app.options.last_profile = n;
                        let _ = save_options(&app.options);
                        keep = false;
                    }
                }
                if ui.button(t("Cancel")).clicked() {
                    keep = false;
                }
            });
        });
        if keep {
            app.new_profile = Some(name);
        }
    }

    if app.confirm_delete {
        let name = app.profile().profile_name.clone();
        egui::Modal::new(egui::Id::unique("del-profile")).show(ctx, |ui| {
            ui.set_width(300.0);
            ui.label(format!("Are you sure you want to delete the '{name}' profile?"));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add(primary_button(t("Delete"))).clicked() {
                    app.profiles.remove(app.cur);
                    app.cur = 0;
                    app.options.last_profile = app.profiles[0].profile_name.clone();
                    let _ = save_options(&app.options);
                    app.confirm_delete = false;
                }
                if ui.button(t("Cancel")).clicked() {
                    app.confirm_delete = false;
                }
            });
        });
    }

    if app.ask_more {
        egui::Modal::new(egui::Id::unique("ask-more")).show(ctx, |ui| {
            ui.set_width(300.0);
            ui.label(RichText::new(format!("{} page(s) scanned.", app.pages.len())).strong());
            ui.label("Put the next page on the scanner. Scan another page?");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add(primary_button(t("Scan"))).clicked() {
                    app.ask_more = false;
                    app.start_scan(ctx, false, false);
                }
                if ui.button("Done").clicked() {
                    app.ask_more = false;
                }
            });
        });
    }

    if let Some(which) = app.pending_log {
        egui::Modal::new(egui::Id::unique("log-warn")).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.label(RichText::new(t("Logging")).size(16.0).strong());
            ui.label("Logging will reduce performance and could cause occasional instability!");
            ui.label("Are you sure you want to continue?");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add(primary_button(t("OK"))).clicked() {
                    match which {
                        PendingLog::Server => app.server_edit.do_log = true,
                        PendingLog::Options => app.options_edit.logging = true,
                    }
                    app.pending_log = None;
                }
                if ui.button(t("Cancel")).clicked() {
                    app.pending_log = None;
                }
            });
        });
    }

    if let Some((title, text)) = app.message.clone() {
        egui::Modal::new(egui::Id::unique("message")).show(ctx, |ui| {
            ui.set_width(360.0);
            ui.label(RichText::new(title).size(16.0).strong());
            ui.add_space(4.0);
            ui.label(text);
            ui.add_space(8.0);
            if ui.add(primary_button(t("OK"))).clicked() {
                app.message = None;
            }
        });
    }
}
