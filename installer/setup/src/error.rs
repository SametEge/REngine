//! Everything that can stop Setup, and what it may leave behind.

use std::{
    io,
    path::{Path, PathBuf},
};

use semver::Version;

use crate::{
    system::EDITOR,
    text::{Language, size},
};

/// Why a folder cannot hold the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderProblem {
    /// Not a folder on a drive of this computer.
    Place,
    /// The folder belongs to Windows.
    Windows,
    /// Settings and projects are kept there.
    Data,
    /// Other files are already there.
    Occupied,
}

/// A failed or refused run of Setup.
#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    /// The user stopped the work. Nothing was changed.
    #[error("stopped by the user")]
    Cancelled,
    /// An argument is unknown or does not fit.
    #[error("wrong argument: {0}")]
    Argument(String),
    /// Programs of the folder are running.
    #[error("in use: {}", .0.join(", "))]
    InUse(Vec<String>),
    /// Another Setup is at work.
    #[error("another Setup is open")]
    Busy,
    /// A newer version is installed.
    #[error("the newer version {0} is installed")]
    Newer(Version),
    /// A build for development carries no program.
    #[error("this Setup carries no program")]
    Empty,
    /// The file of Setup is incomplete or changed.
    #[error("the package is damaged: {0}")]
    Damaged(String),
    /// The chosen folder does not fit.
    #[error("unusable folder {1}: {0:?}")]
    Folder(FolderProblem, PathBuf),
    /// The drive is full.
    #[error("not enough space, {0} bytes are needed")]
    Space(u64),
    /// Windows refused to write or delete there.
    #[error("no permission to write to {0}")]
    Denied(PathBuf),
    /// A file beside Setup has the name of a system library.
    #[error("foreign library beside Setup: {0}")]
    Foreign(PathBuf),
    /// Windows is too old.
    #[error("Windows build {0} is too old")]
    Old(u32),
    /// The computer cannot draw the editor.
    #[error("no graphics that the editor can use")]
    Graphics,
    /// There is nothing to remove.
    #[error("REngine is not installed")]
    Missing,
    /// A file could not be written, moved or deleted.
    #[error("{0}: {1}")]
    File(PathBuf, #[source] io::Error),
    /// Windows refused the entry in the list of installed apps.
    #[error("entry in Windows: {0}")]
    Entry(#[source] io::Error),
    /// Windows did not start the installed editor.
    #[error("{0} did not start: {1}")]
    Start(PathBuf, #[source] io::Error),
    /// The exchange failed and could not be taken back completely.
    #[error("{0}, and the old files are still in {1}")]
    Half(Box<SetupError>, PathBuf),
}

impl SetupError {
    /// Name the file of an error, and recognize the usual reasons.
    pub(crate) fn file(path: impl AsRef<Path>, error: io::Error) -> Self {
        let path = path.as_ref().to_path_buf();
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::Space(0),
            io::ErrorKind::PermissionDenied => Self::Denied(path),
            _ => Self::File(path, error),
        }
    }

    /// What a script reads after a quiet run. Zero means that everything is done.
    pub fn code(&self) -> u8 {
        match self {
            Self::Argument(_) => 2,
            Self::Cancelled => 3,
            Self::Old(_) | Self::Graphics => 4,
            Self::InUse(_) | Self::Busy => 5,
            Self::Newer(_) => 6,
            _ => 1,
        }
    }

    /// A short heading for the window.
    pub fn title(&self, language: Language) -> &'static str {
        let (english, turkish) = match self {
            Self::InUse(names) if names.iter().any(|n| n == EDITOR) => {
                ("REngine is open", "REngine açık")
            }
            Self::InUse(_) => ("A program is still in use", "Bir program hâlâ kullanılıyor"),
            Self::Busy => ("Setup is already open", "Kurulum zaten açık"),
            Self::Newer(_) => ("A newer version is installed", "Daha yeni bir sürüm kurulu"),
            Self::Old(_) => ("This Windows is too old", "Bu Windows çok eski"),
            Self::Graphics => (
                "This computer cannot draw REngine",
                "Bu bilgisayar REngine'i çizemiyor",
            ),
            Self::Space(_) => ("Not enough space", "Yeterli yer yok"),
            Self::Folder(..) => ("Choose another folder", "Başka bir klasör seçin"),
            Self::Denied(_) => ("Windows refused access", "Windows erişime izin vermedi"),
            Self::Foreign(_) => (
                "Start Setup in another folder",
                "Kurulumu başka bir klasörde başlatın",
            ),
            Self::Empty | Self::Damaged(_) => {
                ("This Setup file is incomplete", "Bu kurulum dosyası eksik")
            }
            Self::Missing => ("REngine is not installed", "REngine kurulu değil"),
            Self::Cancelled => ("Setup was stopped", "Kurulum durduruldu"),
            Self::Argument(_) => ("Setup cannot do this", "Kurulum bunu yapamaz"),
            Self::Start(..) => ("REngine did not start", "REngine açılmadı"),
            Self::Entry(_) => ("Windows refused an entry", "Windows bir kaydı kabul etmedi"),
            Self::File(..) | Self::Half(..) => {
                ("A file could not be changed", "Bir dosya değiştirilemedi")
            }
        };
        language.pick(english, turkish)
    }

    /// What happened, what it means for the user's files, and what to do next.
    pub fn message(&self, language: Language) -> String {
        let pick = |english: &str, turkish: &str| language.pick(english, turkish).to_owned();
        match self {
            Self::Cancelled => pick(
                "Nothing was changed on this computer.",
                "Bu bilgisayarda hiçbir şey değişmedi.",
            ),
            Self::Argument(what) => match language {
                Language::English => format!("Setup does not know this argument: {what}"),
                Language::Turkish => format!("Kurulum bu parametreyi tanımıyor: {what}"),
            },
            Self::InUse(names) if names.iter().any(|n| n == EDITOR) => pick(
                "Save your work in REngine and close it. Then try again. \
                 Setup never closes it for you, so nothing unsaved is lost.",
                "REngine'de işinizi kaydedin ve programı kapatın, sonra yeniden deneyin. \
                 Kaydedilmemiş işiniz kaybolmasın diye kurulum onu kendisi kapatmaz.",
            ),
            Self::InUse(names) => {
                let names = names.join(", ");
                match language {
                    Language::English => {
                        format!("Close the program that uses these files, then try again: {names}")
                    }
                    Language::Turkish => {
                        format!(
                            "Şu dosyaları kullanan programı kapatın ve yeniden deneyin: {names}"
                        )
                    }
                }
            }
            Self::Busy => pick(
                "Finish or close the other Setup window first.",
                "Önce diğer kurulum penceresini bitirin ya da kapatın.",
            ),
            Self::Newer(version) => match language {
                Language::English => format!(
                    "Version {version} is already here. Setup does not replace it with an older \
                     one, because the older one may not open your newest projects."
                ),
                Language::Turkish => format!(
                    "Bilgisayarınızda {version} sürümü var. Eski sürüm yeni projelerinizi \
                     açamayabileceği için kurulum onu daha eskisiyle değiştirmez."
                ),
            },
            Self::Empty => pick(
                "It was built for development and carries no program.",
                "Geliştirme için derlenmiş, içinde program yok.",
            ),
            Self::Damaged(_) => pick(
                "Download it again. Nothing was changed on this computer.",
                "Dosyayı yeniden indirin. Bu bilgisayarda hiçbir şey değişmedi.",
            ),
            Self::Folder(problem, folder) => {
                let reason = match problem {
                    FolderProblem::Place => language.pick(
                        "Choose a folder on a drive of this computer.",
                        "Bu bilgisayardaki bir sürücüden klasör seçin.",
                    ),
                    FolderProblem::Windows => language.pick(
                        "This folder belongs to Windows.",
                        "Bu klasör Windows'a ait.",
                    ),
                    FolderProblem::Data => language.pick(
                        "REngine keeps your settings and projects there, so the program needs \
                         another place.",
                        "REngine ayarlarınızı ve projelerinizi burada tutuyor. Program için başka \
                         bir yer gerekli.",
                    ),
                    FolderProblem::Occupied => language.pick(
                        "Other files are already in this folder.",
                        "Bu klasörde başka dosyalar var.",
                    ),
                };
                format!("{reason}\n{}", folder.display())
            }
            Self::Space(needed) => match language {
                Language::English => format!(
                    "Free at least {} on the drive and try again.",
                    size(*needed)
                ),
                Language::Turkish => {
                    format!(
                        "Sürücüde en az {} yer açın ve yeniden deneyin.",
                        size(*needed)
                    )
                }
            },
            Self::Denied(path) => match language {
                Language::English => format!(
                    "Setup may not change this file or folder. Close other programs that may use \
                     it, then try again:\n{}",
                    path.display()
                ),
                Language::Turkish => format!(
                    "Kurulumun bu dosyayı ya da klasörü değiştirme izni yok. Onu kullanıyor \
                     olabilecek programları kapatın ve yeniden deneyin:\n{}",
                    path.display()
                ),
            },
            Self::Foreign(library) => match language {
                Language::English => format!(
                    "This file lies beside Setup and has the name of a part of Windows. It could \
                     run instead of the real one, so Setup stops here:\n{}\nMove Setup into an \
                     empty folder and start it there.",
                    library.display()
                ),
                Language::Turkish => format!(
                    "Kurulumun yanındaki bu dosya Windows'un bir parçasıyla aynı adı taşıyor. \
                     Gerçeğinin yerine çalışabileceği için kurulum burada duruyor:\n{}\nKurulum \
                     dosyasını boş bir klasöre taşıyın ve orada başlatın.",
                    library.display()
                ),
            },
            Self::Old(_) => pick(
                "REngine needs Windows 10 version 1809 or newer. Update Windows first.",
                "REngine için Windows 10 sürüm 1809 veya daha yenisi gerekli. Önce Windows'u \
                 güncelleyin.",
            ),
            Self::Graphics => pick(
                "No graphics card or driver was found that can draw the editor. Update the \
                 graphics driver first. You can also install anyway.",
                "Editörü çizebilen bir ekran kartı ya da sürücü bulunamadı. Önce ekran kartı \
                 sürücünüzü güncelleyin. İsterseniz yine de kurabilirsiniz.",
            ),
            Self::Missing => pick("There is nothing to remove.", "Kaldırılacak bir şey yok."),
            Self::File(path, error) => match language {
                Language::English => format!(
                    "Close other programs that may use it, then try again:\n{}\n{error}",
                    path.display()
                ),
                Language::Turkish => format!(
                    "Onu kullanıyor olabilecek programları kapatın ve yeniden deneyin:\n{}\n{error}",
                    path.display()
                ),
            },
            Self::Start(path, error) => match language {
                Language::English => format!(
                    "Open Setup again and choose “Repair”.\n{}\n{error}",
                    path.display()
                ),
                Language::Turkish => format!(
                    "Kurulumu yeniden açın ve “Onar” seçeneğini kullanın.\n{}\n{error}",
                    path.display()
                ),
            },
            Self::Entry(error) => match language {
                Language::English => {
                    format!("Windows refused the entry in the list of apps.\n{error}")
                }
                Language::Turkish => {
                    format!("Windows uygulama listesine kaydı kabul etmedi.\n{error}")
                }
            },
            Self::Half(reason, folder) => match language {
                Language::English => format!(
                    "{}\nThe old files are kept in:\n{}\nRun Setup again to repair REngine.",
                    reason.message(language),
                    folder.display()
                ),
                Language::Turkish => format!(
                    "{}\nEski dosyalar burada duruyor:\n{}\nREngine'i onarmak için kurulumu \
                     yeniden çalıştırın.",
                    reason.message(language),
                    folder.display()
                ),
            },
        }
    }
}

/// Something that did not work out, although the run as a whole succeeded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// Windows can only draw in software here.
    SlowGraphics,
    /// The graphics check gave no usable answer.
    UnknownGraphics,
    /// The shortcut in the Start menu could not be written.
    StartMenu,
    /// The shortcut on the desktop could not be written.
    Desktop,
    /// The entry in the menu of folders could not be written.
    FolderMenu,
    /// Saved keys are still in Windows.
    KeysLeft,
    /// Settings are still in this folder.
    SettingsLeft(PathBuf),
    /// These projects could not be deleted.
    ProjectsLeft(Vec<PathBuf>),
    /// Files that Setup did not write stay in the program folder.
    FilesLeft(PathBuf),
}

impl Note {
    /// The note for the last page.
    pub fn text(&self, language: Language) -> String {
        let pick = |english: &str, turkish: &str| language.pick(english, turkish).to_owned();
        match self {
            Self::SlowGraphics => pick(
                "This computer has no suitable graphics card. REngine opens, but it will be slow.",
                "Bu bilgisayarda uygun bir ekran kartı yok. REngine açılır ama yavaş çalışır.",
            ),
            Self::UnknownGraphics => pick(
                "The graphics card gave no answer. If REngine does not open, update its driver.",
                "Ekran kartı yanıt vermedi. REngine açılmazsa sürücüsünü güncelleyin.",
            ),
            Self::StartMenu => pick(
                "The Start menu shortcut could not be created.",
                "Başlat menüsü kısayolu oluşturulamadı.",
            ),
            Self::Desktop => pick(
                "The desktop shortcut could not be created.",
                "Masaüstü kısayolu oluşturulamadı.",
            ),
            Self::FolderMenu => pick(
                "The entry in the folder menu could not be created.",
                "Klasör menüsüne kayıt eklenemedi.",
            ),
            Self::KeysLeft => pick(
                "Saved keys are still in Windows Credential Manager.",
                "Kayıtlı anahtarlar hâlâ Windows Kimlik Bilgileri Yöneticisi'nde.",
            ),
            Self::SettingsLeft(folder) => match language {
                Language::English => format!("Some settings are still in {}", folder.display()),
                Language::Turkish => format!("Bazı ayarlar hâlâ burada: {}", folder.display()),
            },
            Self::ProjectsLeft(folders) => {
                let names: Vec<_> = folders.iter().map(|f| f.display().to_string()).collect();
                let names = names.join(", ");
                match language {
                    Language::English => format!("These projects could not be deleted: {names}"),
                    Language::Turkish => format!("Şu projeler silinemedi: {names}"),
                }
            }
            Self::FilesLeft(folder) => match language {
                Language::English => format!(
                    "Files that do not belong to REngine stay in {}",
                    folder.display()
                ),
                Language::Turkish => format!(
                    "REngine'e ait olmayan dosyalar yerinde kaldı: {}",
                    folder.display()
                ),
            },
        }
    }
}
