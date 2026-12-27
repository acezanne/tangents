//! Setup's plugins: tg-plate as a plugin for other music programs, placed with a local install.
//! The app carries them as `apps/tangents-clap/bundle.sh` packs them, one thing a format, in a
//! [`DIR`] folder among its resources ([`Places::plugins`]); a copy of the app without them
//! offers none. Each format goes to a folder of the owner's choosing, preset to where the
//! system's hosts look ([`folders`]). Placing is a copy step like the app's own: something there
//! already that differs is moved aside first, under a name no host takes for a plugin.

use super::{How, Places, Plan, Step, What, writable_at};
use crate::portable::Os;
use std::path::{Path, PathBuf};

/// The folder of plugins among the app's resources.
pub const DIR: &str = "plugins";

/// A format the plugins come in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Clap,
    Vst3,
    /// Audio Units (macOS only).
    Au,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Clap, Format::Vst3, Format::Au];

    pub fn label(self) -> &'static str {
        match self {
            Format::Clap => "clap",
            Format::Vst3 => "vst3",
            Format::Au => "au",
        }
    }

    /// The plugin's name in its folder (a file or a folder, as the format and system have it).
    pub fn file(self) -> &'static str {
        match self {
            Format::Clap => "tangents.clap",
            Format::Vst3 => "tangents.vst3",
            Format::Au => "tangents.component",
        }
    }

    /// Whether `p` is named as one of the plugins is.
    pub fn names(p: &Path) -> bool {
        Format::ALL.iter().any(|f| p.file_name().is_some_and(|n| n == f.file()))
    }
}

/// One format asked for, and the folder it goes in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginAt {
    pub format: Format,
    pub folder: PathBuf,
}

/// Where each format's hosts look on `os`, preferred first: the owner's own folders, where the
/// system has them, need no administrator (macOS, Linux); Windows' shared ones come first, as
/// every host looks there, then the owner's.
pub fn folders(os: Os, home: Option<&Path>, var: impl Fn(&str) -> Option<PathBuf>) -> Vec<(Format, PathBuf)> {
    let mut out = Vec::new();
    match os {
        Os::Mac => {
            let named = [(Format::Clap, "CLAP"), (Format::Vst3, "VST3"), (Format::Au, "Components")];
            for base in home.map(|h| h.join("Library")).into_iter().chain([PathBuf::from("/Library")]) {
                out.extend(named.iter().map(|(f, n)| (*f, base.join("Audio").join("Plug-Ins").join(n))));
            }
        }
        Os::Windows => {
            let named = [(Format::Clap, "CLAP"), (Format::Vst3, "VST3")];
            let own = var("LOCALAPPDATA").map(|l| l.join("Programs").join("Common"));
            for base in var("COMMONPROGRAMFILES").into_iter().chain(own) {
                out.extend(named.iter().map(|(f, n)| (*f, base.join(n))));
            }
        }
        Os::Other => {
            out.extend(home.iter().flat_map(|h| [(Format::Clap, h.join(".clap")), (Format::Vst3, h.join(".vst3"))]));
        }
    }
    out
}

impl Places {
    /// The formats this system has a folder for.
    pub fn plugin_formats(&self) -> Vec<Format> {
        Format::ALL.into_iter().filter(|f| self.plugin_folders.iter().any(|(g, _)| g == f)).collect()
    }

    /// The preset folder of `format`: the first that can be written to, else the first.
    pub fn default_plugin_folder(&self, format: Format) -> Option<PathBuf> {
        let mut of = self.plugin_folders.iter().filter(|(f, _)| *f == format).map(|(_, p)| p);
        let first = of.clone().next();
        of.find(|p| writable_at(p)).or(first).cloned()
    }

    /// The folder of plugins this copy of the app carries: [`DIR`] among its resources (the
    /// bundle's on macOS, `Resources` beside `bin` as it is packed elsewhere), else the
    /// executable's own folder (a build in its checkout, the plugins packed beside it). None:
    /// it carries none.
    pub fn plugins(&self) -> Option<PathBuf> {
        let bin = self.exe.as_deref()?.parent()?;
        let packed = bin.parent().map(|top| top.join(super::PACKED[0]).join(DIR));
        packed.into_iter().chain([bin.to_path_buf()]).find(|d| Format::ALL.iter().any(|f| d.join(f.file()).exists()))
    }

    /// The plugin of `format` this copy carries.
    pub fn plugin(&self, format: Format) -> Option<PathBuf> {
        self.plugins().map(|d| d.join(format.file())).filter(|p| p.exists())
    }
}

/// The work of placing the plugins asked for (a local install's second part).
pub fn plan_plugins(at: &[PluginAt], p: &Places) -> Result<Plan, String> {
    let how = if p.os == Os::Mac { How::Bundle } else { How::Plain };
    let steps = at
        .iter()
        .map(|a| {
            let from = p.plugin(a.format).ok_or_else(|| format!("this copy of tangents has no {} plugin with it", a.format.label()))?;
            Ok(Step::Copy { from, to: a.folder.join(a.format.file()), how, what: What::Plugin })
        })
        .collect::<Result<Vec<Step>, String>>()?;
    Ok(Plan { steps, program: None })
}
