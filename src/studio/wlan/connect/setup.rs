//! Guided setup from Send to Machine. Settings has its own compact form.
use super::*;
use crate::{account, dialog, theme};
use egui::{Sense, Ui, pos2};

const W: f32 = 404.;
const LANDING_PAGE: &str = "https://zigzag.diy/connect-usb/";

fn show_landing_page() {
    crate::sew::open_url(LANDING_PAGE);
}

pub(super) fn landing_link(ui: &mut Ui, label: &str) {
    let accent = pal_ui(ui).accent;
    let link = ui.add(egui::Link::new(RichText::new(label).size(12.5).color(accent)));
    let center = link.rect.right_center() + egui::vec2(8., 0.);
    let tip = center + egui::vec2(3., -3.);
    let pen = egui::Stroke::new(1.2, accent);
    ui.painter().line_segment([center - egui::vec2(3., -3.), tip], pen);
    ui.painter().add(egui::Shape::line(
        vec![tip - egui::vec2(6., 0.), tip, tip + egui::vec2(0., 6.)],
        pen,
    ));
    if link.clicked() {
        show_landing_page();
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Stage {
    #[default]
    Intro,
    Network,
    Account,
    Verify,
    Pair,
}

#[derive(Default)]
pub(crate) struct Flow {
    page: Stage,
    machine: Option<String>,
    introduced: bool,
    wifi_help: bool,
    include_sign_in: bool,
    focus_email: bool,
    pub(super) pairing: bool,
    intro_image: Option<egui::TextureHandle>,
}

impl Flow {
    fn network(&mut self, guest: bool) {
        self.page = Stage::Network;
        self.wifi_help = false;
        self.include_sign_in = guest && !DIRECT;
    }
}

/// A stick pairs with this computer on its own network with no account
/// (the eight digits it shows). Only its six-character code, which adds
/// it to an account, asks for one: so signing in is offered then, never
/// required to get through setup.
fn account_code(typed: &str) -> bool {
    pairing_code(typed).is_some_and(|c| c.len() == 6)
}

impl Studio {
    fn finish_setup(&mut self) {
        self.wlan.setup.page = Stage::Intro;
        self.wlan.setup.pairing = false;
        self.wlan.setup.machine = None;
        self.wlan.page = Page::Main;
        self.wlan.shown_page = Page::Main;
        self.wlan.slide = None;
        self.wlan.connect.code.clear();
        self.wlan.connect.address = None;
        self.wlan.connect.address_open = false;
        self.wlan.connect.error = None;
    }

    pub(in crate::wlan) fn connect_setup(&mut self, ctx: &egui::Context) {
        self.take_account_news();
        let signed_in = self.account.file().account.is_some();
        if self.wlan.setup.machine.is_none() {
            self.wlan.setup.machine = self.send_profile().map(|p| p.id.clone());
        }
        let flow = &mut self.wlan.setup;
        if flow.page == Stage::Intro {
            #[cfg(not(test))]
            if !flow.introduced {
                flow.introduced = crate::dock::config_file("connect-introduction-seen")
                    .is_some_and(|p| p.exists());
            }
            if flow.introduced {
                flow.network(!signed_in);
            }
        }
        if matches!(flow.page, Stage::Account | Stage::Verify) {
            if signed_in {
                flow.page = Stage::Pair;
            } else if matches!(self.account.step, account::Step::Code(_)) {
                flow.page = Stage::Verify;
            }
        }
        if flow.page == Stage::Pair {
            if !signed_in && !DIRECT {
                flow.network(true);
            } else if flow.pairing {
                self.wlan.connect.poll(ctx);
                if self.wlan.connect.pending.is_none() {
                    flow.pairing = false;
                    if self.wlan.connect.error.is_none() {
                        self.finish_setup();
                        ctx.request_repaint();
                        return;
                    }
                }
            }
        }
        let page = flow.page;
        let title = match page {
            Stage::Intro => NAME,
            Stage::Account | Stage::Verify => tr("ZigZag account"),
            Stage::Network | Stage::Pair => tr("Add ZigZag Connect"),
        };
        let mut open = true;
        let area = ctx.content_rect();
        let id = egui::Id::unique("connect-setup");
        let mut window = egui::Window::new(title).id(id);
        if self.browse_send_open() {
            let layer = egui::LayerId::new(egui::Order::Foreground, id);
            ctx.memory_mut(|m| m.set_modal_layer(layer));
            window = window.order(layer.order);
        }
        let shown = window
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .title_frame(theme::title_frame(ctx))
            .frame(egui::Frame::window(&ctx.global_style()).inner_margin(egui::Margin::same(16)))
            .default_pos(pos2(area.right() - W - 46., area.top() + 70.))
            .default_width(W)
            .show(ctx, |ui| {
                ui.set_width(W);
                ui.spacing_mut().item_spacing.y = 8.;
                if page != Stage::Intro {
                    setup_steps(ui, page, self.wlan.setup.include_sign_in);
                    theme::hline(ui);
                    ui.add_space(2.);
                }
                match page {
                    Stage::Intro => self.connect_intro_page(ui),
                    Stage::Network => self.connect_network_page(ui),
                    Stage::Pair => self.connect_pair_page(ui),
                    Stage::Account | Stage::Verify => self.connect_account_page(ui),
                }
            });
        if !open {
            self.wlan.open = self.browse_send_open() || page == Stage::Intro;
            self.finish_setup();
        } else if page != Stage::Intro
            && page == self.wlan.setup.page
            && self.wlan.page == Page::Connect
            && !self.wlan.setup.pairing
            && self.account.busy.is_none()
            && let Some(w) = shown
            && discovery_back(ctx, w.response.rect)
        {
            self.wlan.connect.error = None;
            match page {
                Stage::Verify => {
                    self.account.step = account::Step::Email;
                    self.account.error = None;
                    self.wlan.setup.page = Stage::Account;
                    self.wlan.setup.focus_email = true;
                }
                // (Sign-in was a side step from pairing, not on the way to it.)
                Stage::Account if DIRECT => {
                    self.wlan.setup.include_sign_in = false;
                    self.wlan.setup.page = Stage::Pair;
                }
                Stage::Pair | Stage::Account => self.wlan.setup.network(!signed_in),
                _ => self.finish_setup(),
            }
        }
    }
    fn connect_intro_page(&mut self, ui: &mut Ui) {
        ui.horizontal_top(|ui|{
            let image=self.wlan.setup.intro_image.get_or_insert_with(||stick_image(ui.ctx()));
            ui.add(egui::Image::new((image.id(),egui::vec2(106.,138.))).alt_text(tr("ZigZag Connect USB stick with a poppy on its screen")));
            ui.add_space(5.);
            ui.vertical(|ui|{
                ui.set_width(ui.available_width());
                ui.add_space(7.);
                ui.spacing_mut().item_spacing.y=8.;
                ui.label(RichText::new(tr("Send designs over Wi-Fi")).size(16.).strong());
                ui.label(tr("ZigZag Connect is a Wi-Fi USB stick that stays plugged into your embroidery machine. Designs you send from ZigZag appear in the machine’s USB menu."));
                landing_link(ui, tr("Learn more about ZigZag Connect"));
            });
        });
        theme::hline(ui);
        dialog::buttons(ui, |ui| {
            if dialog::primary(ui, tr("Set up ZigZag Connect"), true).clicked() {
                self.wlan.setup.introduced = true;
                #[cfg(not(test))]
                if let Some(marker) = crate::dock::config_file("connect-introduction-seen") {
                    if let Some(folder) = marker.parent() {
                        let _ = std::fs::create_dir_all(folder);
                    }
                    let _ = std::fs::write(marker, b"1");
                }
                self.wlan
                    .setup
                    .network(self.account.file().account.is_none());
            }
            if dialog::secondary(ui, tr("Cancel")).clicked() {
                self.finish_setup();
            }
        });
    }
    fn connect_network_page(&mut self, ui: &mut Ui) {
        let guest = !DIRECT && self.account.file().account.is_none();
        let s = &mut self.wlan.setup;
        ui.horizontal_top(|ui| {
            ui.add_space(4.);
            stick_screen(ui, Screen::Qr);
            ui.add_space(6.);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y=7.;
                ui.label(RichText::new(tr("Set up Wi-Fi")).size(16.).strong());
                ui.label(tr("Scan the QR code on the stick with your phone and choose your 2.4 GHz Wi-Fi network."));
                if setup_help_link(ui,if s.wifi_help {tr("Hide setup help")} else {tr("Setup help")}){s.wifi_help=!s.wifi_help;}
            });
        });
        if s.wifi_help {
            ui.label(tr("Plug in the stick and join ZigZag-Setup on your phone. If setup doesn’t open, visit 192.168.4.1 on your phone."));
            ui.label(tr(
                "Is the stick already on Wi-Fi? Continue to the next step.",
            ));
        }
        theme::hline(ui);
        dialog::buttons(ui, |ui| {
            if dialog::primary(
                ui,
                if guest {
                    tr("Continue to sign in")
                } else {
                    tr("Continue to pairing")
                },
                true,
            )
            .clicked()
            {
                if guest {
                    self.account.error = None;
                    self.wlan.setup.focus_email = true;
                    self.wlan.setup.page = Stage::Account;
                } else {
                    self.wlan.setup.page = Stage::Pair;
                }
            }
            if dialog::secondary(ui, tr("Cancel")).clicked() {
                self.finish_setup()
            }
        });
    }
    fn connect_account_page(&mut self, ui: &mut Ui) {
        let p = pal_ui(ui);
        let checking = self.wlan.setup.page == Stage::Verify;
        let s = &mut self.account;
        let busy = s.busy.is_some();
        let email = match &s.step {
            account::Step::Code(email) => email.clone(),
            account::Step::Email => s.email.trim().to_string(),
        };
        let can_submit = if checking {
            ui.vertical_centered(|ui| {
                ui.add_space(4.);
                ui.label(RichText::new(tr("Verify your email")).size(17.).strong());
                ui.label(tr!(
                    "Enter the sign-in code sent to {email}.",
                    email = email
                ));
                ui.add_space(5.);
                let field = ui.add(
                    egui::TextEdit::singleline(&mut s.code)
                        .id_salt("email-verification")
                        .hint_text("000 000")
                        .char_limit(7)
                        .align(egui::Align2::CENTER_CENTER)
                        .font(egui::FontId::monospace(36.))
                        .margin(egui::Margin::symmetric(12, 8))
                        .desired_width(216.),
                );
                if field.changed() {
                    s.error = None;
                }
                ui.label(tr("You’ll use the code on your stick in the next step."));

                ui.add_space(4.);
            });
            s.code.chars().filter(char::is_ascii_digit).count() == 6
        } else {
            ui.label(
                RichText::new(tr("Sign in or create an account"))
                    .size(17.)
                    .strong(),
            );
            ui.colored_label(p.secondary, tr("We’ll email you a sign-in code."));
            let email_font = egui::FontId::proportional(15.);
            let field = ui.add(
                egui::TextEdit::singleline(&mut s.email)
                    .id_salt("account-email")
                    .font(email_font.clone())
                    .hint_text(RichText::new("hello@example.com").font(email_font))
                    .margin(egui::Margin {
                        right: 30,
                        ..egui::Margin::symmetric(8, 5)
                    })
                    .desired_width(f32::INFINITY),
            );
            if std::mem::take(&mut self.wlan.setup.focus_email) {
                field.request_focus();
            }
            let valid = valid_sign_in_email(&s.email);
            if valid {
                draw_check(
                    ui,
                    field.rect.right_center() - egui::vec2(16., 0.),
                    15.,
                    good(p),
                );
            }
            ui.ctx().accesskit_node_builder(field.id, |node| {
                node.set_label(tr("Email address"));
                if valid {
                    node.set_description(tr("Valid email format"));
                }
            });
            if field.changed() {
                s.error = None;
            }
            valid
        };
        if let Some(error) = &s.error {
            ui.colored_label(p.error, error);
        }
        dialog::buttons(ui, |ui| {
            if dialog::primary(
                ui,
                if checking {
                    tr("Verify email")
                } else {
                    tr("Send sign-in code")
                },
                can_submit && !busy,
            )
            .clicked()
            {
                if checking {
                    let digits = self
                        .account
                        .code
                        .chars()
                        .filter(char::is_ascii_digit)
                        .collect::<String>();
                    let guest = self.share.store().guest.clone();
                    self.account_job(move |base| {
                        account::verify(base, &email, &digits, guest.as_deref())
                    });
                } else {
                    self.account_job(move |base| account::start(base, &email));
                }
            }
            if busy {
                ui.spinner();
            }
            if !checking && dialog::secondary(ui, tr("Cancel")).clicked() {
                self.finish_setup();
            }
        });
    }
    fn connect_pair_page(&mut self, ui: &mut Ui) {
        // (What's typed outlives the panel being made again for whoever
        // has just signed in, or for nobody.)
        let typed = std::mem::take(&mut self.wlan.connect.code);
        let guest = DIRECT && self.account.signed_in().is_none();
        let login = if guest { Some(self.connect_local()) } else { self.connect_login() };
        self.wlan.connect.code = typed;
        let Some(login) = login else {
            ui.label(crate::share::no_server());
            return;
        };
        let s = &mut self.wlan.connect;
        let waiting = self.wlan.setup.pairing;
        if s.pending.is_some() && !waiting {
            s.poll(ui.ctx());
        }
        ui.horizontal_top(|ui| {
            ui.add_space(4.);
            stick_screen(ui, match () {
                () if waiting => Screen::Linked,
                () if s.error.is_some() => s.screen,
                () => Screen::Code,
            });
            ui.add_space(6.);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 7.;
                let title = tr("Enter the pairing code");
                // (Paired once: signed in, ZigZag adds it to the account
                // itself. An older stick's six characters are still taken.)
                let how = if guest {
                    tr("With the screen facing you and the USB plug pointing down, hold BOOT, the button on the left, for two seconds and let go. Then enter the eight digits it shows.")
                } else {
                    tr("With the screen facing you and the USB plug pointing down, hold BOOT, the button on the left, for two seconds and let go. Then enter the eight digits it shows. It's added to your account too, to send from anywhere.")
                };
                if s.error.is_some() {
                    // In place of the instructions, until the next try: were
                    // they back at the first digit, the code would move.
                    said(ui, s, Some((title, 16.)));
                } else {
                    ui.label(RichText::new(title).size(16.).strong());
                    ui.label(how);
                }
                let opened = ways(ui, s);
                if s.address_open && let Some(address) = &mut s.address {
                    ui.add_space(3.);
                    address_field(ui, address, egui::Margin::symmetric(10, 5), !waiting, opened);
                }
                // (Room around the code: it's what the page is for.)
                ui.add_space(6.);
                ui.add(
                    egui::TextEdit::singleline(&mut s.code)
                        .id_salt("device-pairing-code")
                        .align(egui::Align2::CENTER_CENTER)
                        .hint_text("1234 5678")
                        .font(egui::FontId::monospace(28.))
                        // (Eight digits, and the space they're shown with.)
                        .char_limit(9)
                        .desired_width(177.)
                        .margin(egui::Margin::symmetric(10, 5))
                        .interactive(!waiting),
                );
                ui.add_space(6.);
            });
        });
        theme::hline(ui);
        if waiting {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr("Waiting for the stick to confirm…"));
            });
        } else {
            dialog::buttons(ui, |ui| {
                let code = pairing_code(&self.wlan.connect.code);
                // The six characters add the stick to an account: with
                // none, that's where this goes, and back here after.
                if guest && account_code(&self.wlan.connect.code) {
                    if dialog::primary(ui, tr("Continue to sign in"), true).clicked() {
                        self.account.error = None;
                        self.wlan.setup.focus_email = true;
                        self.wlan.setup.include_sign_in = true;
                        self.wlan.setup.page = Stage::Account;
                    }
                } else if dialog::primary(
                    ui,
                    tr("Pair device"),
                    code.is_some() && self.wlan.connect.pending.is_none() && self.wlan.connect.address_reads(),
                )
                .clicked()
                {
                    self.wlan.setup.pairing = true;
                    self.wlan.connect.pairing_machine = self.wlan.setup.machine.clone();
                    self.wlan.connect.start(ui.ctx(), login, code);
                }
                if dialog::secondary(ui, tr("Cancel")).clicked() {
                    self.finish_setup();
                }
            });
        }
    }
}
fn valid_sign_in_email(input: &str) -> bool {
    let email = input.trim();
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    if email.encode_utf16().count() > 254 || local.encode_utf16().count() > 64 {
        return false;
    }
    let Some((_, suffix)) = domain.rsplit_once('.') else {
        return false;
    };
    local.split('.').all(|part| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_alphanumeric() || "!#$%&'*+-/=?^_`{|}~".contains(c))
    }) && domain.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c.is_alphanumeric() || c == '-')
    }) && suffix.chars().count() >= 2
        && suffix.chars().any(char::is_alphabetic)
}

fn good(p: theme::Pal) -> Color32 {
    if p.dark {
        Color32::from_rgb(98, 215, 159)
    } else {
        Color32::from_rgb(14, 132, 86)
    }
}
fn setup_help_link(ui: &mut Ui, name: &str) -> bool {
    let p = pal_ui(ui);
    ui.add(egui::Label::new(RichText::new(name).size(12.5).color(p.accent)).sense(Sense::click()))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}
fn draw_check(ui: &Ui, at: egui::Pos2, size: f32, color: Color32) {
    ui.painter().add(egui::Shape::line(
        vec![
            at + egui::vec2(-0.43, 0.) * size,
            at + egui::vec2(-0.13, 0.31) * size,
            at + egui::vec2(0.45, -0.32) * size,
        ],
        egui::Stroke::new(size * 0.14, color),
    ));
}
fn setup_steps(ui: &mut Ui, page: Stage, sign_in: bool) {
    let titles: &[&str] = if sign_in {
        &["Wi-Fi", tr("Sign in"), tr("Pair device")]
    } else {
        &["Wi-Fi", tr("Pair device")]
    };
    let current = match page {
        Stage::Network => 0,
        Stage::Account | Stage::Verify => 1,
        Stage::Pair => 1 + usize::from(sign_in),
        _ => return,
    };
    let line_width = if sign_in { 20. } else { 46. };
    let p = pal_ui(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = if sign_in { 5. } else { 7. };
        let labels: f32 = titles
            .iter()
            .map(|t| {
                ui.painter()
                    .layout_no_wrap((*t).to_owned(), egui::FontId::proportional(12.5), p.text)
                    .size()
                    .x
            })
            .sum();
        let n = titles.len() as f32;
        let row =
            labels + n * 19. + (n - 1.) * line_width + (3. * n - 2.) * ui.spacing().item_spacing.x;
        ui.add_space(((ui.available_width() - row) * 0.5).max(0.));
        for (i, &title) in titles.iter().enumerate() {
            if i > 0 {
                let (line, _) = ui.allocate_exact_size(egui::vec2(line_width, 1.), Sense::hover());
                ui.painter().hline(
                    line.x_range(),
                    line.center().y,
                    egui::Stroke::new(1., p.separator),
                );
            }
            let ink = if i == current {
                p.accent
            } else if i < current {
                good(p)
            } else {
                p.secondary
            };
            let (circle, _) = ui.allocate_exact_size(egui::Vec2::splat(19.), Sense::hover());
            ui.painter().circle_filled(
                circle.center(),
                9.5,
                if i > current { p.pressed } else { ink },
            );
            if i < current {
                draw_check(ui, circle.center(), 11., Color32::WHITE);
            } else {
                ui.painter().text(
                    circle.center(),
                    egui::Align2::CENTER_CENTER,
                    (i + 1).to_string(),
                    egui::FontId::proportional(11.5),
                    if i > current { ink } else { p.on_accent() },
                );
            }
            ui.label(RichText::new(title).size(12.5).color(ink));
        }
    });
}
/// What the picture of the stick has on its screen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Screen {
    /// To set up its Wi-Fi with.
    Qr,
    /// The eight digits that pair it.
    #[default]
    Code,
    Linked,
    /// No stick was found.
    Missing,
    /// It's there, but can't be connected to.
    Blocked,
    /// It has no code to pair with now.
    NoCode,
}

/// A small outline of the physical stick. The QR symbol carries no data.
fn stick_screen(ui: &mut Ui, screen: Screen) {
    use egui::{Align2, FontId, Rect, Stroke, StrokeKind, Vec2};
    let (r, resp) = ui.allocate_exact_size(Vec2::new(50., 90.), Sense::hover());
    let paint = ui.painter();
    let palette = pal_ui(ui);
    let ink = if screen == Screen::Missing {
        // (Fainter: it isn't there.)
        palette.secondary
    } else if palette.dark {
        Color32::WHITE
    } else {
        palette.text
    };
    let at = |x: f32, y: f32| r.left_top() + Vec2::new(x, y);
    let line = Stroke::new(1.4, ink);
    let outline = |x, y, w, h, round: u8, stroke: Stroke| {
        paint.rect_stroke(
            Rect::from_min_size(at(x, y), Vec2::new(w, h)),
            round,
            stroke,
            StrokeKind::Middle,
        );
    };
    outline(3., 2., 44., 70., 6, line);
    paint.add(egui::Shape::line(
        vec![at(15., 72.), at(15., 87.), at(35., 87.), at(35., 72.)],
        line,
    ));
    for x in [19., 28.] {
        outline(x, 79., 3., 3., 0, Stroke::new(1., ink));
    }
    match screen {
        Screen::Qr => {
            // Three location markers, plus a few short marks to suggest the QR code.
            let stroke = Stroke::new(1.7, ink);
            for (x, y) in [(12., 24.), (28., 24.), (12., 40.)] {
                outline(x, y, 10., 10., 1, stroke);
                paint.rect_filled(
                    Rect::from_min_size(at(x + 3.5, y + 3.5), Vec2::splat(3.)),
                    0,
                    ink,
                );
            }
            for (x, y, w, h) in [
                (27., 39., 3., 6.),
                (33., 39., 6., 3.),
                (30., 45., 6., 3.),
                (27., 48., 3., 3.),
                (36., 45., 3., 6.),
            ] {
                paint.rect_filled(Rect::from_min_size(at(x, y), Vec2::new(w, h)), 0, ink);
            }
            resp.on_hover_text(tr("Scan the QR code on your stick."));
        }
        Screen::Linked => draw_check(ui, at(25., 37.), 21., ink),
        Screen::Missing => {
            paint.text(at(25., 37.), Align2::CENTER_CENTER, "?", FontId::proportional(30.), ink);
        }
        Screen::Blocked => {
            // Wi-Fi's rings, struck through.
            let from = at(25., 46.);
            for radius in [7., 13., 19.] {
                let arc = (0..=16).map(|i| {
                    let a = (-135. + 90. * i as f32 / 16.).to_radians();
                    from + Vec2::new(a.cos(), a.sin()) * radius
                });
                paint.add(egui::Shape::line(arc.collect(), Stroke::new(2., ink)));
            }
            paint.circle_filled(from, 2.2, ink);
            let strike = [at(13., 25.), at(37., 49.)];
            paint.line_segment(strike, Stroke::new(6., ui.visuals().window_fill));
            paint.line_segment(strike, Stroke::new(2., ink));
        }
        Screen::NoCode => {
            // Where the digits go, with none there.
            for y in [31., 47.] {
                for i in 0..4 {
                    let x = 9.5 + 8.6 * i as f32;
                    paint.line_segment([at(x, y), at(x + 5.2, y)], Stroke::new(2., ink));
                }
            }
        }
        Screen::Code => {
            for (code, y) in [("1234", 29.), ("5678", 45.)] {
                paint.text(
                    at(25., y),
                    Align2::CENTER_CENTER,
                    code,
                    FontId::monospace(14.),
                    ink,
                );
            }
            resp.on_hover_text(tr("Example pairing code on the stick"));
        }
    }
}

fn discovery_back(ctx: &egui::Context, bar: egui::Rect) -> bool {
    egui::Area::new(egui::Id::unique("discovery-back"))
        .order(egui::Order::Foreground)
        .fixed_pos(bar.left_top() + Vec2::new(5., 2.))
        .show(ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(Vec2::splat(26.), egui::Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Back")));
            if resp.hovered() || resp.has_focus() {
                ui.painter().rect_filled(r, 5., pal_ui(ui).hover);
            }
            let ink = if resp.has_focus() {
                pal_ui(ui).accent
            } else {
                ui.visuals().widgets.inactive.fg_stroke.color
            };
            crate::icons::paint(ui.painter(), r.shrink(4.), Icon::ChevronLeft, ink);
            resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(tr("Back"))
                .clicked()
        })
        .inner
}

/// Use the same icon tile, line spacing, and send action as discovered destinations.

fn stick_row(
    ui: &mut egui::Ui,
    first: impl FnOnce(&mut egui::Ui),
    status: &str,
    online: bool,
    width: f32,
    state: Option<&SendState>,
    tip: &str,
    details: impl FnOnce(&mut egui::Ui),
) -> bool {
    let right = ui.max_rect().right();
    let live = matches!(state, Some(SendState::Confirmed | SendState::Sending(_)));
    let p = pal_ui(ui);
    let color = if live { crate::sew::GOOD } else { p.secondary };
    let inner = slot_framed(ui, false, |ui| {
        let r = mark_tile(ui);
        let center = r.center();
        let ink = egui::Stroke::new(1.5, p.accent);
        let plug = egui::Rect::from_center_size(center + Vec2::new(0., 7.), Vec2::new(6., 5.));
        let case = egui::Rect::from_center_size(center - Vec2::new(0., 2.5), Vec2::new(12., 15.));
        ui.painter()
            .rect_stroke(plug, 0.75, ink, egui::StrokeKind::Inside);
        ui.painter()
            .rect_stroke(case, 2.5, ink, egui::StrokeKind::Inside);
        ui.painter().line_segment(
            [
                case.center() - Vec2::new(2.5, 3.),
                case.center() + Vec2::new(2.5, -3.),
            ],
            ink,
        );
        // A green dot over the icon's corner says it's online. One that's
        // off says nothing.
        if online {
            let at = center + Vec2::new(8.5, 8.);
            ui.painter().circle_filled(at, 6., ui.visuals().window_fill);
            ui.painter().circle_filled(at, 4.5, crate::sew::GOOD);
            ui.interact(egui::Rect::from_center_size(at, Vec2::splat(13.)), ui.scope_id().with("online"), Sense::hover())
                .on_hover_text(tr("Online"));
        }
        two_line_block(
            ui,
            |ui| {
                // The name gives way to the status, cut short with an
                // ellipsis: neither runs under the button.
                let status = (!status.is_empty()).then(|| {
                    ui.painter().layout_no_wrap(status.to_owned(), egui::FontId::proportional(11.5), color)
                });
                let beside = status.as_ref().map_or(0., |s| s.size().x + ui.spacing().item_spacing.x);
                let room = ui.available_width() - (width - SEND_W);
                ui.scope(|ui| {
                    ui.set_max_width((room - beside).max(SEND_W + ROW_GAP + 60.));
                    first(ui);
                });
                if let Some(status) = status {
                    ui.add(egui::Label::new(status).truncate());
                }
            },
            |ui| {
                ui.set_max_width((ui.available_width() - width - ROW_GAP).max(100.));
                details(ui);
            },
            None,
        );
    });
    let rect = inner.response.rect;
    let at = egui::Rect::from_center_size(
        Pos2::new(right - width * 0.5, rect.center().y),
        Vec2::new(width, SEND_SIZE),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("stick-send")
            .max_rect(at)
            .layout(egui::Layout::centered_and_justified(
                egui::Direction::LeftToRight,
            )),
    );
    let Some(state) = state else {
        child
            .add(egui::Spinner::new().size(16.))
            .on_hover_text(tr("Connecting…"));
        return false;
    };
    let button = send_button(&mut child, state);
    let response = if tip.is_empty() {
        button
    } else {
        button.on_hover_text(tip)
    };
    // A second click on the same target can land on Stop or Retry.
    response.clicked() && !response.double_clicked() && !response.triple_clicked()
}

impl Studio {
    pub(in crate::wlan) fn start_connect_setup(&mut self) {
        self.wlan.setup.page = Stage::Intro;
        self.wlan.setup.machine = self.send_profile().map(|p| p.id.clone());
        self.wlan.connect.error = None;
        self.wlan.page = Page::Connect;
    }

    /// The link to set a stick up. (Not for a machine with Wi-Fi of its
    /// own, which has no need of one: Settings can still pair it.)
    pub(in crate::wlan) fn use_connect_link(&self, ui: &mut Ui) -> bool {
        if self.offers_connect() && !self.sends_wifi() && !self.has_connect_stick() {
            let text = tr("Use ZigZag Connect");
            let r = ui
                .add(
                    egui::Label::new(RichText::new(text).size(11.5).color(pal_ui(ui).accent))
                        .truncate()
                        .sense(Sense::click()),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
            r.clicked()
        } else {
            false
        }
    }

    /// The machine lists only need devices if this Mac has used Connect.
    pub(crate) fn update_connect(&mut self, ctx: &egui::Context, badges_only: bool) {
        if let Some(news) = self.wlan.connect.news.take() {
            self.ws.status = news;
        }
        if badges_only && (self.wlan.open || (self.settings_ui.open
            && self.settings_ui.section == crate::settings::Section::Connect))
        {
            return;
        }
        let Some(account) = self.account.file().account.as_ref() else {
            // With no account, there are still the sticks paired here.
            if direct::any() {
                let login = self.connect_local();
                self.wlan.connect.update_local(ctx, login, badges_only);
            } else if !self.wlan.connect.email.is_empty() {
                self.wlan.connect = Default::default();
            }
            return;
        };
        // The Document panel is always visible. Fetch once per sign-in for
        // the Z, leaving regular status polling to Send and Connect.
        let panel = &self.wlan.connect;
        if badges_only && panel.email == account.email && panel.pending.is_none() {
            return;
        }
        if let Some(login) = self.connect_login() {
            let panel = &mut self.wlan.connect;
            if badges_only && panel.pending.is_none() && panel.machines.is_empty()
                && panel.legacy_machine.is_none()
            {
                return;
            }
            panel.poll(ctx);
            if panel.pending.is_none()
                && panel
                    .refresh
                    .map_or(panel.error.is_none(), |t| t <= Instant::now())
            {
                panel.start(ctx, login, None);
            }
        }
    }

    pub(in crate::wlan) fn connect_destinations(&mut self, ui: &mut Ui, snap: &Snap) {
        let Some(profile) = self.send_profile() else {
            return;
        };
        let ctx = ui.ctx().clone();
        let mut another = false;
        let mut send = None;
        let settings = std::cell::Cell::new(false);
        let panel = &self.wlan.connect;
        let machine = &profile.name;
        for d in panel
            .sticks
            .iter()
            .filter(|s| panel.matches(s, &profile.id))
        {
            let last = snap.sent.as_ref().filter(|s| matches!(&s.to, Dest::Stick(id) if id == &d.id));
            let retry = last.is_some() && (snap.failed()
                || self.wlan.queue.as_ref().is_some_and(|q| !q.all_sent()));
            let check = retry && snap.connect_batch.as_ref().is_some_and(|b| b.checking());
            let sent = !retry && last.is_some_and(|s| {
                let left = Duration::from_secs(3).saturating_sub(s.finished.elapsed());
                if left.is_zero() {
                    return false;
                }
                ctx.request_repaint_after(left);
                true
            });
            let active = snap.sending_stick.as_deref() == Some(d.id.as_str());
            let connecting = !active && panel.connecting(d);
            let needs_online = d.holds() && self.connect_format() == Some("exp") && !check;
            let status = if active {
                ""
            } else if let Some(label) = d.ota.progress() {
                label
            } else if connecting {
                tr("Connecting…")
            } else if panel.paired.as_ref() == Some(&d.id) && !sent && !retry {
                tr("Paired")
            } else {
                ""
            };
            let state = if active {
                self.stick_progress(snap)
            } else if needs_online || !(d.online || d.holds())
                || d.ota.active()
                || panel.files_busy(&d.id)
                || self.connect_format().is_none()
                || snap.sending.is_some()
                || snap.ejecting
            {
                SendState::Off
            } else if check {
                SendState::Check
            } else if retry {
                SendState::Retry
            } else if sent {
                SendState::Confirmed
            } else {
                SendState::Ready
            };
            let width = stick_button_width(ui, &d.id, (!connecting).then_some(&state));
            let label = d.label();
            let clicked = ui
                .push_id(&d.id, |ui| {
                    stick_row(
                        ui,
                        |ui| {
                            if name_menu(ui, machine).clicked() {
                                settings.set(true);
                            }
                        },
                        status,
                        d.online && !connecting,
                        width,
                        (!connecting).then_some(&state),
                        if active { "" } else { &d.name },
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 4.;
                            let text = ui.add(
                                egui::Label::new(
                                    RichText::new(&label).size(11.5).color(pal_ui(ui).accent),
                                )
                                .truncate()
                                .sense(Sense::click()),
                            );
                            let (r, arrow) =
                                ui.allocate_exact_size(egui::Vec2::splat(10.), Sense::click());
                            crate::icons::paint(
                                ui.painter(),
                                r,
                                Icon::ChevronDown,
                                pal_ui(ui).accent,
                            );
                            let dropdown = text
                                .union(arrow)
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            egui::Popup::menu(&dropdown).show(|ui| {
                                ui.set_min_width(190.);
                                if ui.button(tr("Change machine…")).clicked() {
                                    settings.set(true);
                                    ui.close();
                                }
                                if ui.button(tr("Pair another device…")).clicked() {
                                    another = true;
                                    ui.close();
                                }
                                ui.separator();
                                if ui.button(tr("Learn more about ZigZag Connect")).clicked() {
                                    show_landing_page();
                                    ui.close();
                                }
                            });
                        },
                    )
                })
                .inner;
            if d.holds() && !active && !retry {
                let hint = if needs_online {
                    transfer::online_for_colors()
                } else {
                    tr("A design sent now is saved to the stick when it's next online.")
                };
                ui.add(egui::Label::new(RichText::new(hint).size(11.5).weak()).wrap());
            }
            if retry && !active {
                ui.push_id(("send-error", &d.id), |ui| {
                    if snap.connect_batch.as_ref().is_some_and(|batch| batch.show_failure(ui)) {
                        return;
                    }
                    if let Some(Err(message)) = last.map(|s| &s.result) {
                        crate::theme::callout(ui, pal_ui(ui).error, Icon::Warning, message);
                    }
                });
            }
            if clicked {
                if matches!(state, SendState::Sending(_)) {
                    snap.stop.request();
                } else if matches!(state, SendState::Ready | SendState::Retry | SendState::Check) {
                    send = Some(d.id.clone());
                }
            }
        }
        if let Some(error) = &panel.error {
            ui.colored_label(pal_ui(ui).error, error);
            if ui.button(tr("Refresh")).clicked() {
                self.wlan.connect.error = None;
                self.wlan.connect.refresh = None;
            }
        }
        if settings.get() {
            self.open_settings(settings::Section::Connect);
        }
        if another {
            self.start_connect_setup();
        }
        if let Some(id) = send {
            let result = if self.browse_send_open() {
                self.start_queue(&ctx, Dest::Stick(id))
            } else {
                self.send_to_stick(ctx, id)
            };
            if let Err(e) = result {
                self.wlan.connect.error = Some(e);
            }
        }
    }
}
