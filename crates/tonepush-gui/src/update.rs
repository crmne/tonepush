//! Is there a newer TonePush than the one running, and can this copy become it?
//!
//! Updates install themselves by fastframe-update's `policy`, shared with
//! the other fastframe apps: a newer release on the same major version
//! downloads in the background and installs at the next start, before any
//! window opens, while Install updates automatically is on (the default). A
//! new major version, the switch off, or a person who went back to an older
//! version waits for Restart to update.
//!
//! The check is a courtesy, not a feature: it asks GitHub once a day, off the
//! UI thread, and if the answer does not arrive - no network, rate limited,
//! GitHub down - nothing is said. An editor that nags about its own version
//! while you are trying to hear a preset has its priorities wrong.
//!
//! When a newer release exists, fastframe-update decides whether this copy may
//! replace itself. A copy that a package manager owns (Homebrew, the AUR, a
//! .deb or .rpm) never does: the settings say which tool updates it. A copy
//! that may downloads only when asked, checks the release's signature against
//! the key compiled in here, and restarts only when asked again.
//!
//! A release is announced only once its signed checksums verify, so a copy
//! that cannot update itself trusts the same signature a download would. Such
//! a copy shows the command its package manager updates it with, to copy.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use egui::RichText;
use fastframe_update::policy::{self, Offer};
pub use fastframe_update::{DownloadState, ManagedUpdate, Receipt, Release, Unsupported};
use fastframe_update::{
    MacConfig, PackageManager, Request, Response, Transport, UpdateConfig, Updater, CHECK_INTERVAL,
};

use crate::theme;

/// The version this binary was built as.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Where a person goes to get a newer one.
pub const RELEASES: &str = "https://github.com/crmne/tonepush/releases/latest";

/// TonePush's releases, as the updater needs to know them.
///
/// The slug names the release assets (`tonepush-v0.7.0-macos-universal.dmg`),
/// the Homebrew cask, the portable marker (`tonepush-portable.txt`), the
/// macOS bundle's executable and the `tonepush 0.7.0` that `--version`
/// answers. The bundle identifier is the one in `packaging/macos/Info.plist`.
pub const CONFIG: UpdateConfig = UpdateConfig {
    // The Linux and Windows archives carry the `tonepush` command-line tool
    // beside the editor. The editor is the one this updater installs, and only
    // a running `tonepush-gui` next to the marker replaces itself.
    portable_executable: Some("tonepush-gui"),
    macos: MacConfig {
        bundle_ids: &["rocks.tonepush.editor"],
        executable_names: &[],
        legacy_bundle_names: &[],
    },
    // Releases sign checksums.txt with the matching private key; a release
    // without a valid signature is never downloaded.
    publisher_key: Some(include_str!("../../../assets/update-public-key.hex")),
    ..UpdateConfig::new("crmne/tonepush", "TonePush", "tonepush", VERSION)
};

/// What `--version` prints. The previous release's update helper runs a
/// downloaded TonePush with `--version` and accepts it only on this answer.
pub fn version_line() -> String {
    format!("{} {VERSION}", CONFIG.slug)
}

/// At start, before any window opens: installs the update an earlier run
/// downloaded when it installs on its own (a newer release on this major
/// version, automatic updates on, not one the person went back from). Hands
/// it to the helper, which waits for this process to quit, installs it and
/// starts the new version, rolling back if it does not start; the caller
/// quits when this answers true. Also remembers the newest version that ran.
pub fn install_kept(arguments: &[String]) -> bool {
    let mut config = crate::config::Config::load();
    let before = config.newest_run.clone();
    let newest = policy::newest_run(VERSION, before.as_deref());
    if before.as_deref() != Some(newest.as_str()) {
        config.newest_run = Some(newest);
        config.save();
    }
    let updater = updater();
    let kept = match updater.kept() {
        Ok(Some(kept)) => kept,
        Ok(None) => return false,
        Err(error) => {
            eprintln!("the downloaded update did not check out: {error:#}");
            return false;
        }
    };
    // Nothing is open yet, so nothing can be disturbed.
    if !policy::installs_at_start(
        VERSION,
        kept.version(),
        config.installs_updates(),
        before.as_deref(),
        true,
    ) {
        return false;
    }
    eprintln!("installing TonePush {} before it starts", kept.version());
    match updater.handoff(kept, arguments.to_vec()) {
        Ok(()) => true,
        Err(error) => {
            eprintln!("could not install the downloaded update: {error:#}");
            false
        }
    }
}

/// The updater, over the same HTTP client the rest of TonePush uses.
pub fn updater() -> Updater {
    Updater::new(CONFIG, UreqTransport::new())
}

/// fastframe-update's [`Transport`] over ureq.
///
/// It must not follow redirects: the updater follows them itself, and only
/// to GitHub's release hosts. Statuses are answers, not errors, for the same
/// reason.
struct UreqTransport(ureq::Agent);

impl UreqTransport {
    fn new() -> Self {
        Self(
            ureq::config::Config::builder()
                .http_status_as_error(false)
                .max_redirects(0)
                .timeout_connect(Some(Duration::from_secs(15)))
                // Long enough for the whole disk image on a slow line.
                .timeout_global(Some(Duration::from_secs(15 * 60)))
                .build()
                .new_agent(),
        )
    }
}

impl Transport for UreqTransport {
    fn get(&self, request: &Request<'_>) -> anyhow::Result<Response> {
        let response = self
            .0
            .get(request.url)
            .header("Accept", request.accept)
            .header("User-Agent", request.user_agent)
            .call()?;
        let status = response.status().as_u16();
        let location = response
            .headers()
            .get("location")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        Ok(Response {
            status,
            location,
            body: Box::new(response.into_body().into_reader()),
        })
    }
}

/// How a person updates a copy that cannot update itself, in TonePush's words.
pub fn advice(reason: &Unsupported) -> String {
    match reason {
        Unsupported::Homebrew => "Installed with Homebrew: update it with brew upgrade.".into(),
        Unsupported::SystemPackage(PackageManager::Pacman) => {
            "Installed from the AUR: update it with your AUR helper or pacman.".into()
        }
        Unsupported::SystemPackage(PackageManager::Apt) => {
            "Installed from a .deb package: update it with apt or your software center.".into()
        }
        Unsupported::SystemPackage(PackageManager::Dnf) => {
            "Installed from an .rpm package: update it with dnf or your software center.".into()
        }
        Unsupported::SystemDirectory => {
            "Installed system-wide: update it through the package manager that installed it.".into()
        }
        // TonePush ships its Flatpak as a bundle, which has no remote for
        // `flatpak update` to read.
        Unsupported::Flatpak => {
            "Installed from a Flatpak bundle: install the new version's bundle from the release \
             page."
                .into()
        }
        Unsupported::Snap => "Installed with Snap: update it with snap refresh.".into(),
        Unsupported::Nix => "Installed with Nix: update it through Nix.".into(),
        Unsupported::Cargo => "Built with cargo install: update it the same way.".into(),
        Unsupported::MissingAsset => {
            "This release has no update for this copy. Download it from the release page.".into()
        }
        Unsupported::MoveToApplications => {
            "Move TonePush to Applications, then open it again to update it here.".into()
        }
        // A copy built from source, or unpacked without its marker: nothing
        // next to it says which files belong to it, so it is not replaced.
        _ => "This copy cannot replace itself. Download the new version from the release page."
            .into(),
    }
}

/// Everything the updater tells the interface, from its threads.
enum Message {
    Checked(Option<Release>),
    /// A found release whose signed checksums verified, and whether this
    /// copy can install it.
    Verified(Release, Support),
    /// A found release whose checksums did not verify: never announced.
    Unverified(Release),
    Progress {
        received: u64,
        total: u64,
    },
    Downloaded(Result<fastframe_update::Prepared, String>),
    HandedOff(Result<(), String>),
}

/// Whether this copy may install a verified release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Support {
    Installable,
    /// Why not, and the package manager's update command when one owns it.
    Refused(Unsupported, Option<ManagedUpdate>),
}

/// The update state the settings show and drive.
pub struct Updates {
    /// When the next check is due; `None` checks on the next frame.
    next_check: Option<Instant>,
    checking: bool,
    /// The newer release, once its signed checksums verified.
    release: Option<Release>,
    /// The release being verified, so a repeated check does not verify it
    /// again.
    verifying: Option<Release>,
    /// Whether this copy may replace itself, once asked.
    support: Option<Support>,
    download: DownloadState,
    /// Handed to the new version: this launch's own arguments.
    relaunch: Vec<String>,
    /// The helper's proof that this launch is an update it installed.
    receipt: Option<Receipt>,
    /// The helper's message when it had to put the previous version back.
    problem: Option<String>,
    /// Install updates automatically, from the config.
    automatic: bool,
    /// The newest version that ran before this one, from the config.
    newest_run: Option<String>,
    tx: Sender<Message>,
    rx: Receiver<Message>,
}

impl Default for Updates {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            next_check: None,
            checking: false,
            release: None,
            verifying: None,
            support: None,
            download: DownloadState::Idle,
            relaunch: Vec::new(),
            receipt: None,
            problem: None,
            automatic: true,
            newest_run: None,
            tx,
            rx,
        }
    }
}

impl Updates {
    /// What this launch brought from the update helper: the receipt of an
    /// update it installed, or the message of one it rolled back.
    pub fn launched(
        &mut self,
        receipt: Option<Receipt>,
        error: Option<String>,
        arguments: Vec<String>,
    ) {
        self.receipt = receipt;
        self.problem = error;
        self.relaunch = arguments;
    }

    /// The person's choice and history, from the config: whether updates
    /// install themselves, and the newest version that ran here.
    pub fn configure(&mut self, automatic: bool, newest_run: Option<String>) {
        self.automatic = automatic;
        self.newest_run = newest_run;
    }

    /// Switches automatic updates on or off for this run; the caller keeps
    /// the choice in the config.
    pub fn set_automatic(&mut self, ctx: &egui::Context, on: bool) {
        self.automatic = on;
        if on && self.offer() == Some(Offer::Automatic) {
            self.download(ctx);
        }
    }

    /// Whether this copy can update itself, once a release is on offer: the
    /// settings show the automatic switch only then, or before any release.
    pub fn replaces_itself(&self) -> bool {
        !matches!(self.support, Some(Support::Refused(..)))
    }

    /// How the release on offer reaches this copy, by fastframe-update's
    /// policy; `None` until a verified release is installable here.
    fn offer(&self) -> Option<Offer> {
        let release = self.release.as_ref()?;
        if self.support != Some(Support::Installable) {
            return None;
        }
        Some(policy::offer(
            VERSION,
            &release.version,
            self.automatic,
            Ok(()),
            self.newest_run.as_deref(),
        ))
    }

    /// The rolled-back update's message, once.
    pub fn take_problem(&mut self) -> Option<String> {
        self.problem.take()
    }

    /// Tells the helper the new version is up, so it keeps it. Called after
    /// the first frame; until then the helper stands ready to roll back.
    pub fn acknowledge(&mut self) {
        if let Some(receipt) = self.receipt.take() {
            std::thread::spawn(move || {
                if let Err(error) = receipt.acknowledge() {
                    eprintln!("could not confirm the update started: {error:#}");
                }
            });
        }
    }

    /// When the daily check is next due, once the first has started.
    pub fn next_check(&self) -> Option<Instant> {
        self.next_check.filter(|_| !self.checking)
    }

    /// Starts the daily check when it is due and takes whatever the threads
    /// have answered.
    pub fn poll(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        if !self.checking && self.next_check.is_none_or(|due| now >= due) {
            self.checking = true;
            self.next_check = Some(now + CHECK_INTERVAL);
            self.spawn(ctx, |_| {
                // Every failure is the same failure: say nothing.
                Message::Checked(updater().check().ok().flatten())
            });
        }
        while let Ok(message) = self.rx.try_recv() {
            self.receive(ctx, message);
        }
    }

    fn receive(&mut self, ctx: &egui::Context, message: Message) {
        match message {
            Message::Checked(release) => {
                self.checking = false;
                // A download already under way or waiting for a restart
                // finishes first; the next day's check offers anything newer.
                let busy = !matches!(
                    self.download,
                    DownloadState::Idle | DownloadState::Failed(_)
                );
                if let Some(release) = release.filter(|_| !busy) {
                    if self.release.as_ref() != Some(&release)
                        && self.verifying.as_ref() != Some(&release)
                    {
                        self.verifying = Some(release.clone());
                        self.spawn(ctx, move |_| verify(release));
                    }
                }
            }
            Message::Verified(release, support) => {
                if self.verifying.as_ref() == Some(&release) {
                    self.verifying = None;
                    self.release = Some(release);
                    self.download = DownloadState::Idle;
                    self.support = Some(support);
                    // Downloading disturbs nothing TonePush does: it reads
                    // the network, not the pedal. It installs at the next
                    // start, or when the person restarts.
                    if self
                        .offer()
                        .is_some_and(|offer| policy::may_download(&offer, true))
                    {
                        self.download(ctx);
                    }
                }
            }
            Message::Unverified(release) => {
                if self.verifying.as_ref() == Some(&release) {
                    self.verifying = None;
                }
            }
            Message::Progress { received, total } => {
                if matches!(self.download, DownloadState::Downloading { .. }) {
                    self.download = DownloadState::Downloading { received, total };
                }
            }
            Message::Downloaded(result) => {
                self.download = match result {
                    Ok(prepared) => DownloadState::Ready(Box::new(prepared)),
                    Err(error) => DownloadState::Failed(error),
                };
            }
            Message::HandedOff(Ok(())) => {
                // The helper waits for this process to exit. Closing the
                // window goes the normal way out, so the pedal is let go
                // cleanly before the new version reconnects to it.
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Message::HandedOff(Err(error)) => self.download = DownloadState::Failed(error),
        }
    }

    fn spawn(
        &self,
        ctx: &egui::Context,
        work: impl FnOnce(&Sender<Message>) -> Message + Send + 'static,
    ) {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let message = work(&tx);
            let _ = tx.send(message);
            ctx.request_repaint();
        });
    }

    fn download(&mut self, ctx: &egui::Context) {
        let Some(release) = self.release.clone() else {
            return;
        };
        if self.support != Some(Support::Installable)
            || !matches!(
                self.download,
                DownloadState::Idle | DownloadState::Failed(_)
            )
        {
            return;
        }
        self.download = DownloadState::Downloading {
            received: 0,
            total: 0,
        };
        let progress_ctx = ctx.clone();
        self.spawn(ctx, move |tx| {
            let tx = tx.clone();
            let result = updater().download(&release, move |received, total| {
                let _ = tx.send(Message::Progress { received, total });
                progress_ctx.request_repaint();
            });
            Message::Downloaded(result.map_err(|error| format!("{error:#}")))
        });
    }

    fn restart(&mut self, ctx: &egui::Context) {
        if !matches!(self.download, DownloadState::Ready(_)) {
            return;
        }
        let DownloadState::Ready(prepared) =
            std::mem::replace(&mut self.download, DownloadState::Installing)
        else {
            return;
        };
        let arguments = self.relaunch.clone();
        self.spawn(ctx, move |_| {
            Message::HandedOff(
                updater()
                    .handoff(*prepared, arguments)
                    .map_err(|error| format!("{error:#}")),
            )
        });
    }

    /// The newer release on offer, if there is one.
    pub fn available(&self) -> Option<&str> {
        self.release
            .as_ref()
            .map(|release| release.version.as_str())
    }

    /// Which TonePush this is and, when a newer one is out, what updating
    /// takes: the TonePush section of the settings. A copy that cannot
    /// replace itself says which tool updates it; one that can downloads
    /// only when asked and restarts only when asked again.
    pub fn offer_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            theme::label(
                ui,
                &format!("TonePush {VERSION}"),
                theme::regular(theme::BODY),
                theme::text(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (label, url) = match &self.release {
                    Some(release) => ("What's new", release_page(release).to_owned()),
                    None => ("Releases", RELEASES.to_owned()),
                };
                if theme::Button::new(label)
                    .ghost()
                    .small()
                    .icon(theme::Icon::ExternalLink)
                    .show(ui)
                    .on_hover_text("Open the release notes on GitHub")
                    .clicked()
                {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                }
            });
        });
        let Some(release) = self.release.clone() else {
            return;
        };
        theme::label(
            ui,
            &format!("TonePush {} is out.", release.version),
            theme::medium(12.5),
            theme::accent(),
        );
        match &self.support {
            None => {
                theme::label(
                    ui,
                    "Checking whether this copy can update itself.",
                    theme::regular(12.0),
                    theme::muted(),
                );
            }
            Some(Support::Refused(reason, managed)) => {
                ui.add(
                    egui::Label::new(
                        RichText::new(advice(reason))
                            .font(theme::regular(12.0))
                            .color(theme::muted()),
                    )
                    .wrap(),
                );
                if let Some(command) = managed.as_ref().and_then(update_command) {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&command)
                                    .monospace()
                                    .size(12.0)
                                    .color(theme::text()),
                            )
                            .wrap(),
                        );
                        if theme::Button::new("Copy")
                            .ghost()
                            .small()
                            .icon(theme::Icon::Copy)
                            .show(ui)
                            .on_hover_text("Copy the command to paste into a terminal")
                            .clicked()
                        {
                            ui.ctx().copy_text(command);
                        }
                    });
                }
            }
            Some(Support::Installable) => match &self.download {
                DownloadState::Idle => {
                    if theme::Button::new(&format!("Update to {}", release.version))
                        .primary()
                        .small()
                        .icon(theme::Icon::Download)
                        .show(ui)
                        .on_hover_text(format!(
                            "Download TonePush {} and check its signature. Nothing is \
                             installed until you restart.",
                            release.version
                        ))
                        .clicked()
                    {
                        self.download(&ctx);
                    }
                }
                DownloadState::Downloading { received, total } => {
                    let progress = if *total > 0 {
                        *received as f32 / *total as f32
                    } else {
                        0.0
                    };
                    theme::label(
                        ui,
                        "Downloading the update",
                        theme::regular(12.0),
                        theme::muted(),
                    );
                    theme::progress(ui, progress, 6.0, None);
                }
                DownloadState::Ready(_) => {
                    if self.offer() == Some(Offer::Automatic) {
                        theme::label(
                            ui,
                            "It installs the next time TonePush starts.",
                            theme::regular(12.0),
                            theme::muted(),
                        );
                    }
                    if theme::Button::new("Restart to update")
                        .primary()
                        .small()
                        .icon(theme::Icon::RotateCw)
                        .show(ui)
                        .on_hover_text(format!(
                            "TonePush closes, lets the pedal go and opens {}. If the new \
                             version does not start, this one comes back.",
                            release.version
                        ))
                        .clicked()
                    {
                        self.restart(&ctx);
                    }
                }
                DownloadState::Installing => {
                    ui.horizontal(|ui| {
                        let (spot, _) =
                            ui.allocate_exact_size(egui::Vec2::splat(16.0), egui::Sense::hover());
                        crate::shell::spin(ui, spot.center(), 5.5);
                        theme::label(ui, "Restarting", theme::regular(12.0), theme::muted());
                    });
                }
                DownloadState::Failed(error) => {
                    let error = error.clone();
                    if theme::Button::new("Retry the update")
                        .small()
                        .show(ui)
                        .clicked()
                    {
                        self.download(&ctx);
                    }
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("The update did not finish: {error}"))
                                .font(theme::regular(12.0))
                                .color(theme::muted()),
                        )
                        .wrap(),
                    );
                }
                // A state a later fastframe adds draws nothing here.
                _ => {}
            },
        }
    }
}

/// The command to copy for a copy a package manager owns. None for the
/// Flatpak: TonePush's is a bundle, which `flatpak update` cannot update.
fn update_command(managed: &ManagedUpdate) -> Option<String> {
    if managed.manager == fastframe_update::Manager::Flatpak {
        return None;
    }
    managed.command.clone()
}

/// Checks a found release's signed checksums, then whether this copy can
/// install it. Any failure to verify is the same failure: say nothing.
fn verify(release: Release) -> Message {
    let updater = updater();
    let Ok(verified) = updater.verify(&release) else {
        return Message::Unverified(release);
    };
    let support = match updater.installable(&verified) {
        Ok(_) => Support::Installable,
        Err(reason) => Support::Refused(reason, updater.managed_update()),
    };
    Message::Verified(release, support)
}

/// The release's own page, or the latest release when GitHub gave none.
fn release_page(release: &Release) -> &str {
    if release.url.starts_with("https://github.com/") {
        &release.url
    } else {
        RELEASES
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn update_config_is_valid() {
        CONFIG.validate().unwrap();
        assert_eq!(CONFIG.current_version, env!("CARGO_PKG_VERSION"));
        assert_eq!(CONFIG.repository, "crmne/tonepush");
        assert_eq!(CONFIG.slug, "tonepush");
        assert!(CONFIG.publisher_key.is_some());
    }

    /// The updater installs the file named here from the archive, so it must
    /// be the editor's binary and not the `tonepush` command-line tool.
    #[test]
    fn the_portable_executable_is_the_editor() {
        // Windows checks text out with CRLF line endings.
        let manifest = include_str!("../Cargo.toml").replace("\r\n", "\n");
        let name = CONFIG.portable_executable.unwrap();
        assert!(
            manifest.contains(&format!("[[bin]]\nname = \"{name}\"")),
            "{name} is not this crate's binary"
        );
        assert_ne!(name, CONFIG.slug);
    }

    /// The Windows installer's marker, in the form fastframe-update reads, so
    /// an installed copy updates by running the next installer. Releases
    /// publish only the Windows Installer package, so an installed copy
    /// updates through it; the Inno Setup script stays only as the old
    /// install the package takes over.
    #[test]
    fn the_windows_installer_carries_the_updaters_marker() {
        let marker = include_str!("../../../packaging/windows/tonepush-installer.txt");
        assert_eq!(marker.trim(), format!("{}-installer-v1", CONFIG.slug));
        // test-installer.ps1 still builds the setup program, to make an install
        // the package takes over, so the script keeps what that install needs.
        let script = include_str!("../../../packaging/windows/tonepush.iss");
        assert!(
            script.starts_with('\u{feff}'),
            "Inno Setup needs a UTF-8 BOM"
        );
        for file in ["tonepush-installer.txt", "tonepush-gui.exe", "tonepush.exe"] {
            assert!(script.contains(file), "tonepush.iss must install {file}");
        }
        assert!(script
            .contains("OutputBaseFilename=tonepush-v{#Version}-{#Arch}-pc-windows-msvc-setup"));
        assert!(script.contains("function InitializeUninstall: Boolean;"));
        let staging = format!(".{}-update-*", CONFIG.slug);
        assert!(script.contains(&format!("Name: \"{{app}}\\{staging}\"")));
        let release = include_str!("../../../.github/workflows/release.yml");
        assert!(!release.contains("tonepush.iss"));
        assert!(!release.contains("dist/*-setup.exe"));
    }

    /// The Windows Installer package, in the contract fastframe-update keeps:
    /// it installs the marker beside the editor into `INSTALLFOLDER`, which
    /// the updater sets to the folder the editor runs from, and it is
    /// published as `<slug>-v<version>-<target>.msi`, and takes over a copy
    /// the Inno Setup program of earlier releases installed.
    #[test]
    fn the_windows_installer_package_keeps_the_updaters_contract() {
        let package = include_str!("../../../packaging/windows/tonepush.wxs");
        for file in ["tonepush-installer.txt", "tonepush-gui.exe", "tonepush.exe"] {
            assert!(
                package.contains(&format!("Name=\"{file}\"")),
                "tonepush.wxs must install {file}"
            );
        }
        assert!(package.contains("<Directory Id=\"INSTALLFOLDER\""));
        assert!(package.contains("Manufacturer=\"Carmine Paolino\""));
        // One code for every version, so each one replaces the last.
        assert!(package.contains("UpgradeCode=\"{B4344637-0747-4C62-BB78-1BD669BAE353}\""));
        assert!(package.contains("<MajorUpgrade"));
        // The updater's working folders go on uninstall, never on upgrade.
        let staging = format!("[INSTALLFOLDER].{}-update-*", CONFIG.slug);
        assert!(package.contains(&staging));
        assert!(package.contains("NOT UPGRADINGPRODUCTCODE"));
        // The Inno Setup installer's AppId, whose install it takes over.
        let script = include_str!("../../../packaging/windows/tonepush.iss");
        let inno = "{E7F9B874-71BE-4DE7-8323-BB09AFBD702F}";
        assert!(script.contains(&format!("AppId={{{inno}")));
        assert!(package.contains(&format!("Uninstall\\{inno}_is1")));
        let packaging = include_str!("../../../native-packages.yaml");
        for target in ["x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"] {
            assert!(packaging.contains(&format!("output: 'tonepush-@TAG@-{target}.msi'")));
        }
        let release = include_str!("../../../.github/workflows/release.yml");
        assert!(release.contains("dist/*.msi"));
    }

    /// The marker the release workflow puts next to the portable editor, in
    /// the exact form fastframe-update reads: `<slug>-portable.txt` holding
    /// `<slug>-portable-v1`.
    #[test]
    fn the_portable_marker_is_the_one_the_updater_reads() {
        let marker = include_str!("../../../packaging/tonepush-portable.txt");
        assert_eq!(marker.trim(), format!("{}-portable-v1", CONFIG.slug));
        // The build job packs the Linux tarballs and the Windows zips from
        // one script, which must copy the marker beside the binaries. The
        // macOS app updates as a bundle and needs none.
        let release = include_str!("../../../.github/workflows/release.yml");
        assert!(
            release.lines().any(|line| line.contains("cp ")
                && line.contains("packaging/tonepush-portable.txt")
                && line.contains("\"dist/$name/\"")),
            "release.yml must put the marker into the portable archives"
        );
    }

    /// The bundle identifier the updater insists on is the one the app is
    /// built with; a mismatch would call every release a foreign bundle.
    #[test]
    fn the_macos_identity_matches_the_bundle() {
        let plist = include_str!("../../../packaging/macos/Info.plist");
        for id in CONFIG.macos.bundle_ids {
            assert!(plist.contains(&format!("<string>{id}</string>")), "{id}");
        }
        assert!(plist.contains(&format!(
            "<key>CFBundleExecutable</key><string>{}</string>",
            CONFIG.slug
        )));
    }

    /// The docs site's download page builds its links from this version, so
    /// a release that forgets it sends people to an old one (0.7.0 did).
    #[test]
    fn the_docs_site_offers_this_version() {
        let site = include_str!("../../../docs/_config.yml");
        let version = env!("CARGO_PKG_VERSION");
        assert!(
            site.contains(&format!("tonepush_version: \"{version}\"")),
            "docs/_config.yml must say tonepush_version: \"{version}\""
        );
        let versions = include_str!("../../../docs/_data/versions.yml");
        assert!(versions.contains(&format!("current: v{version}")));
    }

    /// The answer the previous release's helper checks before installing.
    #[test]
    fn the_version_line_is_the_slug_and_version() {
        assert_eq!(
            version_line(),
            format!("tonepush {}", env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn package_managed_copies_are_told_which_tool_updates_them() {
        for (reason, tool) in [
            (Unsupported::Homebrew, "brew"),
            (Unsupported::SystemPackage(PackageManager::Pacman), "AUR"),
            (Unsupported::SystemPackage(PackageManager::Apt), "apt"),
            (Unsupported::SystemPackage(PackageManager::Dnf), "dnf"),
            (Unsupported::NotPortable, "release page"),
            (Unsupported::MissingAsset, "release page"),
            (Unsupported::Flatpak, "bundle"),
        ] {
            let text = advice(&reason);
            assert!(text.contains(tool), "{reason:?}: {text}");
        }
    }

    /// One request against a local server that answers with a redirect.
    fn serve_once(answer: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/latest", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 1024];
            while !request.ends_with(b"\r\n\r\n") {
                let count = stream.read(&mut buffer).unwrap();
                if count == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..count]);
            }
            stream.write_all(answer.as_bytes()).unwrap();
            String::from_utf8_lossy(&request).into_owned()
        });
        (address, server)
    }

    /// The updater follows redirects itself, only to GitHub's release hosts,
    /// so the transport must hand a redirect back rather than follow it.
    #[test]
    fn the_transport_returns_redirects_instead_of_following_them() {
        let (address, server) = serve_once(
            "HTTP/1.1 302 Found\r\nLocation: https://example.com/elsewhere\r\n\
             Content-Length: 0\r\nConnection: close\r\n\r\n",
        );
        let response = UreqTransport::new()
            .get(&Request {
                url: &address,
                accept: "application/json",
                user_agent: "TonePush/9.9.9",
            })
            .unwrap();
        assert_eq!(response.status, 302);
        assert_eq!(
            response.location.as_deref(),
            Some("https://example.com/elsewhere")
        );
        let request = server.join().unwrap().to_ascii_lowercase();
        assert!(request.contains("user-agent: tonepush/9.9.9"), "{request}");
        assert!(request.contains("accept: application/json"), "{request}");
    }

    #[test]
    fn the_transport_reports_statuses_as_answers() {
        let (address, server) = serve_once(
            "HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\nConnection: close\r\n\r\ngone",
        );
        let mut response = UreqTransport::new()
            .get(&Request {
                url: &address,
                accept: "*/*",
                user_agent: "TonePush/9.9.9",
            })
            .unwrap();
        assert_eq!(response.status, 404);
        let mut body = String::new();
        response.body.read_to_string(&mut body).unwrap();
        assert_eq!(body, "gone");
        server.join().unwrap();
    }

    fn release() -> Release {
        Release {
            version: "99.0.0".into(),
            url: "https://github.com/crmne/tonepush/releases/tag/v99.0.0".into(),
            published_at: None,
        }
    }

    /// A found release asks whether this copy can replace itself; nothing is
    /// downloaded until the person clicks Update.
    #[test]
    fn a_new_release_waits_for_the_person_before_downloading() {
        let ctx = egui::Context::default();
        let mut updates = Updates {
            checking: true,
            ..Updates::default()
        };
        updates.receive(&ctx, Message::Checked(Some(release())));
        assert!(!updates.checking);
        // Not announced until its checksums verify.
        assert_eq!(updates.release, None);
        updates.receive(
            &ctx,
            Message::Verified(release(), Support::Refused(Unsupported::Homebrew, None)),
        );
        assert_eq!(updates.release, Some(release()));
        assert!(matches!(updates.download, DownloadState::Idle));
        // A package-managed copy has no Update button to press, and pressing
        // it anyway does nothing.
        updates.download(&ctx);
        assert!(matches!(updates.download, DownloadState::Idle));
    }

    #[test]
    fn a_check_during_a_download_does_not_replace_it() {
        let ctx = egui::Context::default();
        let mut updates = Updates {
            release: Some(release()),
            support: Some(Support::Installable),
            download: DownloadState::Downloading {
                received: 1,
                total: 2,
            },
            ..Updates::default()
        };
        let newer = Release {
            version: "100.0.0".into(),
            ..release()
        };
        updates.receive(&ctx, Message::Checked(Some(newer)));
        assert_eq!(updates.release, Some(release()));
        assert!(matches!(
            updates.download,
            DownloadState::Downloading { .. }
        ));
    }

    #[test]
    fn a_failed_handoff_can_be_retried() {
        let ctx = egui::Context::default();
        let mut updates = Updates {
            release: Some(release()),
            support: Some(Support::Installable),
            download: DownloadState::Installing,
            ..Updates::default()
        };
        updates.receive(&ctx, Message::HandedOff(Err("no helper".into())));
        assert!(matches!(&updates.download, DownloadState::Failed(e) if e == "no helper"));
        // Restart does nothing without a verified download.
        updates.restart(&ctx);
        assert!(matches!(updates.download, DownloadState::Failed(_)));
    }

    /// The sidebar offers a newer release only once the check has found one.
    #[test]
    fn a_found_release_is_on_offer() {
        let ctx = egui::Context::default();
        // Switched off, so the test downloads nothing.
        let mut updates = Updates {
            automatic: false,
            ..Updates::default()
        };
        assert_eq!(updates.available(), None);
        updates.receive(&ctx, Message::Checked(Some(release())));
        assert_eq!(updates.available(), None);
        updates.receive(&ctx, Message::Verified(release(), Support::Installable));
        assert_eq!(updates.available(), Some("99.0.0"));
    }

    /// A newer release on this major version installs itself; the switch
    /// off, a new major version, or a person who went back asks instead.
    #[test]
    fn a_verified_release_installs_itself_by_the_shared_policy() {
        let verified = |automatic, newest_run: Option<&str>, version: &str| Updates {
            automatic,
            newest_run: newest_run.map(str::to_owned),
            release: Some(Release {
                version: version.into(),
                ..release()
            }),
            support: Some(Support::Installable),
            ..Updates::default()
        };
        let major: u64 = VERSION.split('.').next().unwrap().parse().unwrap();
        let next_minor = format!("{major}.999.0");
        let next_major = format!("{}.0.0", major + 1);
        assert_eq!(
            verified(true, None, &next_minor).offer(),
            Some(Offer::Automatic)
        );
        assert!(matches!(
            verified(false, None, &next_minor).offer(),
            Some(Offer::Ask(_))
        ));
        assert!(matches!(
            verified(true, None, &next_major).offer(),
            Some(Offer::Ask(_))
        ));
        assert!(matches!(
            verified(true, Some(&next_minor), &next_minor).offer(),
            Some(Offer::Ask(_))
        ));
        let mut refused = verified(true, None, &next_minor);
        refused.support = Some(Support::Refused(Unsupported::Homebrew, None));
        assert_eq!(refused.offer(), None);
        assert!(!refused.replaces_itself());
    }

    /// A release whose signed checksums do not verify is never offered.
    #[test]
    fn an_unverified_release_is_not_on_offer() {
        let ctx = egui::Context::default();
        let mut updates = Updates::default();
        updates.receive(&ctx, Message::Checked(Some(release())));
        updates.receive(&ctx, Message::Unverified(release()));
        assert_eq!(updates.available(), None);
        assert_eq!(updates.verifying, None);
    }

    #[test]
    fn a_rolled_back_update_is_reported_once() {
        let mut updates = Updates::default();
        updates.launched(None, Some("restored".into()), vec![]);
        assert_eq!(updates.take_problem().as_deref(), Some("restored"));
        assert_eq!(updates.take_problem(), None);
    }
}
