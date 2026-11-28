//! La fenêtre de réglages (style Verre) : tout ce que le menu permet, en plus clair, et ce qu'il ne
//! permet pas (vocabulaire mot à mot, apps exclues une à une, voix connues à réécouter et nommer,
//! état du chiffrement, de la recherche par le sens et du disque).
//!
//! Comme la frise, elle ne parle pas à macOS : tout passe par [`SourceReglages`]. Les changements
//! prennent le même chemin que ceux du menu, qui reste donc d'accord avec la fenêtre.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use bscreen_core::image::ImageBgra;
use bscreen_core::reglages::{Changement, Reglages};
use gpui::{
    AnyWindowHandle, App, Bounds, ClickEvent, ClipboardItem, Context, FocusHandle, FontWeight, Global, KeyBinding,
    KeyDownEvent, MouseButton, MouseDownEvent, RenderImage, SharedString, Task, TitlebarOptions, Window,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, actions, div, img, point, prelude::*, px, rgb,
    rgba, size,
};

use crate::frise::{en_rendu, icone_loupe};

actions!(reglages, [FermerReglages]);

/// Une app (identifiant et nom affiché).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppConnue {
    pub identifiant: String,
    pub nom: String,
}

/// Une voix connue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Personne {
    pub id: i64,
    /// « Toi », « Camille », « Voix 3 ».
    pub nom: String,
    /// Elle a un vrai nom (pas « Voix 3 »).
    pub nommee: bool,
    pub passages: u32,
    /// Un passage à réécouter existe (hors navigation privée).
    pub ecoutable: bool,
}

/// Tout ce que la fenêtre affiche, relu toutes les quelques secondes.
#[derive(Clone, Debug, Default)]
pub struct EtatReglages {
    pub reglages: Reglages,
    /// Ouvrir à la connexion : `None` si impossible ici (app pas lancée depuis son paquet).
    pub connexion: Option<bool>,
    pub connexion_a_approuver: bool,
    pub apps_exclues: Vec<AppConnue>,
    pub apps_toujours_exclues: Vec<AppConnue>,
    pub personnes: Vec<Personne>,
    /// Place prise et libre, déjà lisibles (« 2,1 Go »).
    pub video: String,
    pub voix: String,
    pub base: String,
    pub libre: String,
    /// Processeur et mémoire de B-Screen sur la dernière minute (« 0,6 % », « 74 Mo »).
    pub processeur: String,
    pub memoire: String,
    /// Les données sont dans l'image chiffrée (ouverte).
    pub chiffre: bool,
    /// Recherche par le sens : (textes compris, textes en attente).
    pub sens: Option<(u64, u64)>,
    /// Recherche dans les images : combien d'images comprises (une par scène).
    pub images: Option<u64>,
    /// L'archive du homelab (phase 10).
    pub archive: EtatArchive,
    /// Ce qu'Ask a retenu de tes corrections (« Retenu : … »), du plus récent au plus ancien.
    pub corrections: Vec<CorrectionRetenue>,
    /// Les sites les plus vus ces 30 derniers jours (domaine, images).
    pub sites_frequents: Vec<(String, u64)>,
    /// Les autorisations de macOS : (nom, à quoi elle sert, accordée, refusée).
    pub autorisations: Vec<(String, String, bool, bool)>,
    pub version: String,
    /// Le compte sur le serveur ; `None` : cette version n'a pas de serveur.
    pub compte: Option<CompteUi>,
    /// La commande qui branche la mémoire dans Claude Code.
    pub commande_mcp: String,
}

/// Le compte, tel que la fenêtre le montre.
#[derive(Clone, Debug, Default)]
pub struct CompteUi {
    /// L'adresse du compte connecté (aucune : pas connecté).
    pub email: Option<String>,
    /// « Formule gratuite », « Abonnement ».
    pub formule: String,
    pub payante: bool,
    /// « 1,2 Go sur 10 Go ; au-delà… ».
    pub place: String,
    /// « Copiée jusqu'au 28/11 à 19:47 », « Tout reste sur ce Mac »…
    pub copie: String,
    pub erreur: Option<String>,
}

/// Une correction retenue par Ask.
#[derive(Clone, Debug)]
pub struct CorrectionRetenue {
    pub id: i64,
    /// « lun. 23/11 21:56 ».
    pub quand: String,
    pub texte: String,
}

/// L'archive du homelab : ce qui est parti, la dernière nuit, le robot Teleport.
#[derive(Clone, Debug, Default)]
pub struct EtatArchive {
    pub fichiers: u64,
    /// Déjà lisible (« 1,2 Go »).
    pub taille: String,
    /// « lun. 23/11 03:10 », ou rien si aucune nuit encore.
    pub derniere: Option<String>,
    pub robot: bool,
}

/// Ce dont la fenêtre a besoin, fourni par l'app (couche macOS).
pub trait SourceReglages: Send + Sync {
    fn etat(&self) -> EtatReglages;
    /// Applique un changement (même chemin que le menu) ; faux si rien n'a changé ou si Julien a refusé.
    fn changer(&self, changement: Changement) -> bool;
    fn changer_connexion(&self, active: bool);
    /// Les apps ouvertes qu'on peut exclure.
    fn apps_ouvertes(&self) -> Vec<AppConnue>;
    fn icone_app(&self, identifiant: &str) -> Option<ImageBgra>;
    /// Les noms propres ajoutés tout seuls au vocabulaire (vus souvent à l'écran). Peut être lent.
    fn vocabulaire_auto(&self) -> Vec<String>;
    fn nommer(&self, personne: i64, nom: &str) -> bool;
    /// Autorisation `rang` : la demander (ou ouvrir les Réglages du Mac si elle est déjà donnée ou refusée).
    fn autorisation(&self, rang: usize);
    /// Oublie une correction retenue par Ask ; faux si elle n'existe plus.
    fn oublier_correction(&self, id: i64) -> bool;
    /// Joue un passage de cette voix ; rend sa durée (s).
    fn ecouter(&self, personne: i64) -> Option<f64>;
    fn arreter_ecoute(&self);
    fn copier_jeton(&self) -> bool;
    /// Ouvre la page web dans le navigateur du Mac (avec son jeton, que la fenêtre ne voit pas).
    fn ouvrir_page_web(&self) -> bool;
    /// « Effacer » (0 : 5 dernières minutes, 1 : dernière heure, 2 : aujourd'hui), avec confirmation.
    fn effacer(&self, rang: usize);
    /// Mode d'essai : photographie la fenêtre (`vue` : la vue native) sous ce nom.
    fn photographier(&self, _vue: *mut std::ffi::c_void, _nom: &str) {}
    /// Prépare un rapport de bug autour de « il y a `il_y_a_min` minutes », le montre dans le Finder
    /// et rend son fichier.
    fn preparer_rapport(&self, _il_y_a_min: u32, _description: &str) -> Result<std::path::PathBuf, String> {
        Err("indisponible".into())
    }
    /// Envoie un rapport préparé (lent : appelé hors du fil principal).
    fn envoyer_rapport(&self, _fichier: &std::path::Path) -> Result<(), String> {
        Err("indisponible".into())
    }
    /// Cette version sait-elle où envoyer les rapports ?
    fn serveur_rapports(&self) -> bool {
        false
    }
    /// « Rechercher une mise à jour » ; faux si cette version ne sait pas se mettre à jour.
    fn verifier_mises_a_jour(&self) -> bool {
        false
    }
    /// Crée le compte ou s'y connecte (lent : hors du fil principal).
    fn ouvrir_compte(&self, _inscription: bool, _email: &str, _mot_de_passe: &str) -> Result<(), String> {
        Err("pas de serveur".into())
    }
    fn deconnecter(&self) {}
}

struct ReglagesOuverts(Option<AnyWindowHandle>);
impl Global for ReglagesOuverts {}

pub fn lier_touches(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("cmd-w", FermerReglages, Some("Reglages"))]);
}

/// Mode d'essai : ouvre les réglages, photographie chaque partie, puis referme.
pub fn essai_photos(cx: &mut App, source: Arc<dyn SourceReglages>) {
    ouvrir(cx, Arc::clone(&source));
    let Some(fenetre) = cx.try_global::<ReglagesOuverts>().and_then(|r| r.0) else {
        return;
    };
    cx.spawn(async move |cx| {
        for (i, section) in Section::TOUTES.into_iter().enumerate() {
            let _ = fenetre.update(cx, |vue, _, cx| {
                if let Ok(vue) = vue.downcast::<FenetreReglages>() {
                    vue.update(cx, |f, cx| {
                        f.section = section;
                        cx.notify();
                    });
                }
            });
            cx.background_executor().timer(Duration::from_millis(1500)).await;
            let source = Arc::clone(&source);
            let _ = fenetre.update(cx, |_, window, _| {
                use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                if let Ok(poignee) = window.window_handle()
                    && let RawWindowHandle::AppKit(appkit) = poignee.as_raw()
                {
                    source.photographier(appkit.ns_view.as_ptr(), &format!("reglages-{}-{section:?}", i + 1));
                }
            });
        }
        let _ = fenetre.update(cx, |_, window, _| window.remove_window());
    })
    .detach();
}

/// Ouvre la fenêtre de réglages (ou la ramène devant si elle est déjà ouverte).
pub fn ouvrir(cx: &mut App, source: Arc<dyn SourceReglages>) {
    if let Some(fenetre) = cx.try_global::<ReglagesOuverts>().and_then(|r| r.0)
        && fenetre.update(cx, |_, window, _| window.activate_window()).is_ok()
    {
        cx.activate(true);
        return;
    }
    let limites = Bounds::centered(None, size(px(LARGEUR), px(HAUTEUR)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(limites)),
        titlebar: Some(TitlebarOptions {
            title: Some(bscreen_core::t!("Réglages de B-Screen", "B-Screen Settings").into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(18.0), px(20.0))),
        }),
        kind: WindowKind::Normal,
        window_background: WindowBackgroundAppearance::Opaque,
        focus: true,
        show: true,
        is_movable: true,
        is_resizable: false,
        is_minimizable: true,
        ..Default::default()
    };
    match cx.open_window(options, |window, cx| cx.new(|cx| FenetreReglages::new(window, cx, source))) {
        Ok(fenetre) => {
            cx.set_global(ReglagesOuverts(Some(fenetre.into())));
            cx.activate(true);
        }
        Err(e) => eprintln!("réglages impossibles : {e}"),
    }
}

const LARGEUR: f32 = 800.0;
const HAUTEUR: f32 = 580.0;
const LARGEUR_COTE: f32 = 214.0;
/// Hauteur de la bande du haut (boutons de la fenêtre), où l'on peut la déplacer.
const BANDE_HAUTE: f32 = 52.0;

// Couleurs du style Verre (celles de la frise : système d'Apple en sombre).
pub(crate) const BLANC: u32 = 0xFFFFFF;
pub(crate) const BLEU: u32 = 0x0A84FF;
pub(crate) const ROUGE: u32 = 0xFF453A;
pub(crate) const VERT: u32 = 0x30D158;
pub(crate) const ORANGE: u32 = 0xFF9F0A;
pub(crate) const SECONDAIRE: u32 = 0xEBEBF599;
pub(crate) const TERTIAIRE: u32 = 0xEBEBF566;
pub(crate) const FOND: u32 = 0x1E1E20;
pub(crate) const FOND_COTE: u32 = 0x161618;
pub(crate) const CARTE: u32 = 0xFFFFFF0D;
pub(crate) const FILET: u32 = 0xFFFFFF14;
pub(crate) const CHOISI: u32 = 0xFFFFFF1F;
pub(crate) const BOUTON: u32 = 0xFFFFFF1F;
pub(crate) const BOUTON_SURVOL: u32 = 0xFFFFFF33;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Section {
    General,
    Voix,
    Confidentialite,
    Recherche,
    Programmes,
    Stockage,
}

impl Section {
    const TOUTES: [Section; 6] = [
        Section::General,
        Section::Voix,
        Section::Confidentialite,
        Section::Recherche,
        Section::Programmes,
        Section::Stockage,
    ];

    fn titre(self) -> &'static str {
        match self {
            Section::General => bscreen_core::t!("Général", "General"),
            Section::Voix => bscreen_core::t!("Voix", "Voices"),
            Section::Confidentialite => bscreen_core::t!("Confidentialité", "Privacy"),
            Section::Recherche => bscreen_core::t!("Recherche", "Search"),
            Section::Programmes => bscreen_core::t!("Autres programmes", "Other programs"),
            Section::Stockage => bscreen_core::t!("Stockage", "Storage"),
        }
    }

    /// Une pastille de couleur devant le nom, comme les Réglages du Mac.
    fn couleur(self) -> u32 {
        match self {
            Section::General => 0x8E8E93,
            Section::Voix => 0xFF375F,
            Section::Confidentialite => BLEU,
            Section::Recherche => 0xBF5AF2,
            Section::Programmes => ORANGE,
            Section::Stockage => VERT,
        }
    }

    fn signe(self) -> &'static str {
        match self {
            Section::General => "⚙",
            Section::Voix => "♪",
            Section::Confidentialite => "✋",
            Section::Recherche => "⌕",
            Section::Programmes => "⌘",
            Section::Stockage => "▤",
        }
    }
}

/// Ce que le clavier remplit.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Saisie {
    Mot(String),
    Nom(i64, String),
    /// Le prochain raccourci tapé (0 : la frise, 1 : Ask, 2 : la pause).
    Raccourci(u8),
    /// Un site à masquer dans la recherche.
    SiteCache(String),
    /// Un site à ne jamais enregistrer.
    Site(String),
    /// Ce qui s'est passé, pour un rapport de bug.
    Probleme(String),
    /// Le compte : l'adresse, puis le mot de passe.
    Email(String),
    MotDePasse(String),
}

pub struct FenetreReglages {
    source: Arc<dyn SourceReglages>,
    etat: EtatReglages,
    section: Section,
    focus: FocusHandle,
    saisie: Option<Saisie>,
    /// Les apps ouvertes, quand on en choisit une à exclure.
    choix_app: Option<Vec<AppConnue>>,
    icones: HashMap<String, Option<Arc<RenderImage>>>,
    logo: Option<Arc<RenderImage>>,
    vocabulaire_auto: Option<Vec<String>>,
    /// La voix en écoute, et un numéro pour effacer l'état à la fin du passage.
    ecoute: Option<(i64, u64)>,
    numero: u64,
    /// Message bref en bas (« Jeton copié »), et son numéro.
    message: Option<(String, u64)>,
    /// Signaler un problème : il y a combien de minutes, et le rapport préparé.
    rapport_il_y_a: u32,
    rapport: Option<std::path::PathBuf>,
    /// Ce que la personne a écrit du problème (gardé quand le champ perd le clavier).
    description_probleme: String,
    /// Le compte : l'adresse tapée, créer (vrai) ou se connecter, une ouverture en cours.
    compte_email: String,
    compte_inscription: bool,
    compte_en_cours: bool,
    _rafraichir: Task<()>,
}

impl Drop for FenetreReglages {
    fn drop(&mut self) {
        if self.ecoute.is_some() {
            self.source.arreter_ecoute();
        }
    }
}

impl FenetreReglages {
    fn new(window: &mut Window, cx: &mut Context<Self>, source: Arc<dyn SourceReglages>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window);
        // Les chiffres (place, processeur, index du sens) bougent : relus toutes les 4 s.
        let rafraichir = cx.spawn(async move |vue, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(4)).await;
                let suite = vue.update(cx, |fenetre, cx| {
                    fenetre.etat = fenetre.source.etat();
                    cx.notify();
                });
                if suite.is_err() {
                    break;
                }
            }
        });
        // Le vocabulaire automatique se calcule sur une semaine de texte : hors du fil principal.
        let pour_calcul = Arc::clone(&source);
        let calcul = cx.background_executor().spawn(async move { pour_calcul.vocabulaire_auto() });
        cx.spawn(async move |vue, cx| {
            let mots = calcul.await;
            let _ = vue.update(cx, |fenetre, cx| {
                fenetre.vocabulaire_auto = Some(mots);
                cx.notify();
            });
        })
        .detach();
        let logo = source.icone_app(bscreen_core::IDENTIFIANT).and_then(en_rendu);
        Self {
            etat: source.etat(),
            source,
            section: Section::General,
            focus,
            saisie: None,
            choix_app: None,
            icones: HashMap::new(),
            logo,
            vocabulaire_auto: None,
            ecoute: None,
            numero: 0,
            message: None,
            rapport_il_y_a: 0,
            rapport: None,
            description_probleme: String::new(),
            compte_email: String::new(),
            compte_inscription: false,
            compte_en_cours: false,
            _rafraichir: rafraichir,
        }
    }

    fn changer(&mut self, changement: Changement, cx: &mut Context<Self>) {
        self.source.changer(changement);
        self.etat = self.source.etat();
        cx.notify();
    }

    fn annoncer(&mut self, texte: impl Into<String>, cx: &mut Context<Self>) {
        self.numero += 1;
        let numero = self.numero;
        self.message = Some((texte.into(), numero));
        cx.notify();
        cx.spawn(async move |vue, cx| {
            cx.background_executor().timer(Duration::from_millis(2200)).await;
            let _ = vue.update(cx, |fenetre, cx| {
                if fenetre.message.as_ref().is_some_and(|(_, n)| *n == numero) {
                    fenetre.message = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn icone(&mut self, identifiant: &str) -> Option<Arc<RenderImage>> {
        if !self.icones.contains_key(identifiant) {
            let icone = self.source.icone_app(identifiant).and_then(en_rendu);
            self.icones.insert(identifiant.to_string(), icone);
        }
        self.icones.get(identifiant).cloned().flatten()
    }

    fn ecouter(&mut self, personne: i64, cx: &mut Context<Self>) {
        if self.ecoute.take().is_some_and(|(id, _)| id == personne) {
            self.source.arreter_ecoute();
            cx.notify();
            return;
        }
        let Some(duree) = self.source.ecouter(personne) else {
            self.annoncer(bscreen_core::t!("Rien à réécouter pour cette voix", "Nothing to play back for this voice"), cx);
            return;
        };
        self.numero += 1;
        let numero = self.numero;
        self.ecoute = Some((personne, numero));
        cx.notify();
        cx.spawn(async move |vue, cx| {
            cx.background_executor().timer(Duration::from_secs_f64(duree.max(0.0) + 0.2)).await;
            let _ = vue.update(cx, |fenetre, cx| {
                if fenetre.ecoute.is_some_and(|(_, n)| n == numero) {
                    fenetre.ecoute = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Le clavier : seulement pour un champ en cours de saisie (mot du vocabulaire, nom d'une voix).
    fn touche(&mut self, evenement: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let touche = &evenement.keystroke;
        if touche.key == "escape" {
            if self.saisie.take().is_some() || self.choix_app.take().is_some() {
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        let longueur_max = if matches!(self.saisie, Some(Saisie::Probleme(_))) { 400 } else if matches!(self.saisie, Some(Saisie::Email(_) | Saisie::MotDePasse(_))) { 120 } else { 40 };
        let Some(saisie) = self.saisie.as_mut() else { return };
        if let Saisie::Raccourci(quel) = *saisie {
            // Les touches seules de modification n'arrivent pas ici : on attend la touche finale.
            let m = &touche.modifiers;
            let mut morceaux: Vec<&str> = Vec::new();
            if m.control {
                morceaux.push("ctrl");
            }
            if m.alt {
                morceaux.push("alt");
            }
            if m.shift {
                morceaux.push("shift");
            }
            if m.platform {
                morceaux.push("cmd");
            }
            let cle = touche.key.to_lowercase();
            morceaux.push(&cle);
            let texte = morceaux.join("+");
            let changement = match quel {
                0 => Changement::RaccourciFrise(texte.clone()),
                1 => Changement::RaccourciAsk(texte.clone()),
                _ => Changement::RaccourciPause(texte.clone()),
            };
            self.saisie = None;
            if self.source.changer(changement) {
                self.annoncer(bscreen_core::tf!("Raccourci : {}", "Shortcut: {}", bscreen_core::reglages::raccourci_lisible(&texte)), cx);
            } else {
                self.annoncer(bscreen_core::t!("Il faut ⌃, ⌥ ou ⌘ avec une lettre, un chiffre, Espace ou F1-F12 (et pas l'autre raccourci)", "Use ⌃, ⌥ or ⌘ with a letter, a digit, Space or F1-F12 (and not the other shortcut)"), cx);
            }
            self.etat = self.source.etat();
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let texte = match saisie {
            Saisie::Probleme(t) if touche.key == "enter" => {
                // Entrée finit la description (le rapport se prépare avec le bouton).
                self.description_probleme = std::mem::take(t);
                self.saisie = None;
                cx.stop_propagation();
                cx.notify();
                return;
            }
            Saisie::Email(t) if touche.key == "enter" => {
                self.compte_email = std::mem::take(t);
                self.saisie = Some(Saisie::MotDePasse(String::new()));
                cx.stop_propagation();
                cx.notify();
                return;
            }
            Saisie::MotDePasse(t) if touche.key == "enter" => {
                let mot_de_passe = std::mem::take(t);
                self.saisie = None;
                self.ouvrir_compte(mot_de_passe, cx);
                cx.stop_propagation();
                cx.notify();
                return;
            }
            Saisie::Mot(t) | Saisie::Nom(_, t) | Saisie::Site(t) | Saisie::SiteCache(t) | Saisie::Probleme(t) | Saisie::Email(t) | Saisie::MotDePasse(t) => t,
            Saisie::Raccourci(_) => return,
        };
        match touche.key.as_str() {
            "enter" => {
                let fini = self.saisie.take();
                match fini {
                    Some(Saisie::Mot(mot)) if !mot.trim().is_empty() => {
                        let mot = mot.trim().to_string();
                        if self.source.changer(Changement::AjouterMot(mot.clone())) {
                            self.annoncer(bscreen_core::tf!("« {mot} » ajouté au vocabulaire", "“{mot}” added to the vocabulary"), cx);
                        } else {
                            self.annoncer(bscreen_core::tf!("« {mot} » y est déjà", "“{mot}” is already there"), cx);
                        }
                        // On reste dans le champ pour enchaîner les mots.
                        self.saisie = Some(Saisie::Mot(String::new()));
                        self.etat = self.source.etat();
                    }
                    Some(Saisie::SiteCache(site)) if !site.trim().is_empty() => {
                        let site = site.trim().to_string();
                        if self.source.changer(Changement::CacherSite(site.clone())) {
                            self.annoncer(bscreen_core::tf!("« {site} » masqué dans la recherche", "“{site}” hidden from search"), cx);
                        } else {
                            self.annoncer(bscreen_core::t!("Pas un site (exemple : youtube.com), ou déjà masqué", "Not a site (example: youtube.com), or already hidden"), cx);
                        }
                        self.etat = self.source.etat();
                    }
                    Some(Saisie::Site(site)) if !site.trim().is_empty() => {
                        let site = site.trim().to_string();
                        if self.source.changer(Changement::ExclureSite(site.clone())) {
                            self.annoncer(bscreen_core::tf!("« {site} » ne sera plus enregistré", "“{site}” will no longer be recorded"), cx);
                        } else {
                            self.annoncer(bscreen_core::t!("Pas un site (exemple : banque.fr), ou déjà dans la liste", "Not a site (example: bank.com), or already in the list"), cx);
                        }
                        self.etat = self.source.etat();
                    }
                    Some(Saisie::Nom(id, nom)) if !nom.trim().is_empty() => {
                        let nom = nom.trim().to_string();
                        if self.source.nommer(id, &nom) {
                            self.annoncer(bscreen_core::tf!("Voix reconnue : {nom}", "Voice recognised: {nom}"), cx);
                        } else {
                            self.annoncer(bscreen_core::t!("Nom pas enregistré", "Name not saved"), cx);
                        }
                        self.etat = self.source.etat();
                    }
                    _ => {}
                }
            }
            "backspace" => {
                texte.pop();
            }
            _ => {
                if !touche.modifiers.platform
                    && !touche.modifiers.control
                    && let Some(caractere) = touche.key_char.as_ref()
                    && !caractere.chars().any(char::is_control)
                    && texte.chars().count() < longueur_max
                {
                    texte.push_str(caractere);
                } else {
                    return;
                }
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn ouvrir_compte(&mut self, mot_de_passe: String, cx: &mut Context<Self>) {
        if self.compte_en_cours || self.compte_email.trim().is_empty() || mot_de_passe.is_empty() {
            return;
        }
        self.compte_en_cours = true;
        let (source, inscription, email) = (Arc::clone(&self.source), self.compte_inscription, self.compte_email.clone());
        let travail = cx.background_executor().spawn(async move { source.ouvrir_compte(inscription, &email, &mot_de_passe) });
        cx.spawn(async move |vue, cx| {
            let resultat = travail.await;
            let _ = vue.update(cx, |f, cx| {
                f.compte_en_cours = false;
                match resultat {
                    Ok(()) => f.annoncer(bscreen_core::t!("Compte connecté", "Account signed in"), cx),
                    Err(e) => f.annoncer(e, cx),
                }
                f.etat = f.source.etat();
                cx.notify();
            });
        })
        .detach();
    }

    /// Le compte : se connecter, ou (connecté) la formule, tout garder sur ce Mac, la copie.
    fn carte_compte(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        use bscreen_core::t;
        let Some(c) = self.etat.compte.clone() else { return div().into_any_element() };
        let lignes = if let Some(email) = &c.email {
            vec![
                ligne(
                    email.clone(),
                    c.formule.clone(),
                    bouton("deconnexion", t!("Se déconnecter", "Sign out")).on_click(cx.listener(|f, _: &ClickEvent, _, cx| {
                        f.source.deconnecter();
                        f.etat = f.source.etat();
                        cx.notify();
                    })),
                )
                .into_any_element(),
                ligne(t!("Place sur le serveur", "Space on the server"), c.place.clone(), div()).into_any_element(),
                ligne(
                    t!("Copie sur le serveur", "Copy on the server"),
                    c.erreur.clone().unwrap_or_else(|| c.copie.clone()),
                    div(),
                )
                .into_any_element(),
            ]
        } else {
            let inscription = self.compte_inscription;
            let email = match &self.saisie {
                Some(Saisie::Email(t)) => Some(t.clone()),
                _ => None,
            };
            let mdp = match &self.saisie {
                Some(Saisie::MotDePasse(t)) => Some("•".repeat(t.chars().count())),
                _ => None,
            };
            let deja = self.compte_email.clone();
            vec![
                ligne(
                    t!("Compte B-Screen", "B-Screen account"),
                    if self.compte_en_cours { t!("Connexion au serveur…", "Contacting the server…") } else { t!("Pas connecté : rien n'est copié", "Not signed in: nothing is copied") },
                    div()
                        .flex()
                        .flex_row()
                        .p(px(2.0))
                        .rounded(px(8.0))
                        .bg(rgba(0x0000002E))
                        .child(segment("se-connecter", t!("Se connecter", "Sign in"), !inscription, cx.listener(|f, _: &ClickEvent, _, cx| {
                            f.compte_inscription = false;
                            cx.notify();
                        })))
                        .child(segment("creer-compte", t!("Créer un compte", "Create account"), inscription, cx.listener(|f, _: &ClickEvent, _, cx| {
                            f.compte_inscription = true;
                            cx.notify();
                        }))),
                )
                .into_any_element(),
                ligne_libre(
                    champ("compte-email", email.as_deref().or((!deja.is_empty()).then_some(deja.as_str())), t!("Adresse e-mail", "Email address"), 220.0)
                        .on_click(cx.listener(|f, _: &ClickEvent, _, cx| {
                            f.saisie = Some(Saisie::Email(f.compte_email.clone()));
                            cx.notify();
                        })),
                    champ("compte-mdp", mdp.as_deref(), t!("Mot de passe, puis Entrée", "Password, then Return"), 220.0)
                        .on_click(cx.listener(|f, _: &ClickEvent, _, cx| {
                            if let Some(Saisie::Email(t)) = f.saisie.take() {
                                f.compte_email = t;
                            }
                            f.saisie = Some(Saisie::MotDePasse(String::new()));
                            cx.notify();
                        })),
                )
                .into_any_element(),
            ]
        };
        carte(Some(t!("Compte", "Account")), lignes).into_any_element()
    }

    /// Aide : signaler un problème (rapport relu avant l'envoi), rapports de plantage, mises à jour.
    fn carte_aide(&mut self, r: &Reglages, cx: &mut Context<Self>) -> gpui::AnyElement {
        use bscreen_core::t;
        let il_y_a = self.rapport_il_y_a;
        let quand = div().flex().flex_row().p(px(2.0)).rounded(px(8.0)).bg(rgba(0x0000002E)).children(
            [(0u32, t!("À l'instant", "Just now")), (30, t!("Il y a 30 min", "30 min ago")), (120, t!("Il y a 2 h", "2 h ago"))]
                .into_iter()
                .map(|(minutes, nom)| {
                    segment(("rapport-quand", minutes as usize), nom, il_y_a == minutes, cx.listener(move |f, _: &ClickEvent, _, cx| {
                        f.rapport_il_y_a = minutes;
                        f.rapport = None;
                        cx.notify();
                    }))
                }),
        );
        let description = match &self.saisie {
            Some(Saisie::Probleme(t)) => Some(t.clone()),
            _ => None,
        };
        let deja_ecrit = self.description_probleme.clone();
        let champ_probleme = champ(
            "probleme",
            description.as_deref().or((!deja_ecrit.is_empty()).then_some(deja_ecrit.as_str())),
            t!("Ce qui s'est passé (facultatif)", "What happened (optional)"),
            260.0,
        )
        .on_click(cx.listener(move |f, _: &ClickEvent, _, cx| {
            if !matches!(f.saisie, Some(Saisie::Probleme(_))) {
                f.saisie = Some(Saisie::Probleme(f.description_probleme.clone()));
            }
            cx.notify();
        }));
        let serveur = self.source.serveur_rapports();
        let preparer = bouton("rapport-preparer", t!("Préparer le rapport", "Prepare report")).on_click(cx.listener(
            move |f, _: &ClickEvent, _, cx| {
                if let Some(Saisie::Probleme(t)) = f.saisie.take() {
                    f.description_probleme = t;
                }
                match f.source.preparer_rapport(f.rapport_il_y_a, &f.description_probleme.clone()) {
                    Ok(fichier) => {
                        f.rapport = Some(fichier);
                        f.annoncer(t!("Rapport prêt : relis-le dans le Finder", "Report ready: review it in the Finder"), cx);
                    }
                    Err(e) => f.annoncer(e, cx),
                }
                cx.notify();
            },
        ));
        let envoyer = self.rapport.clone().filter(|_| serveur).map(|fichier| {
            bouton("rapport-envoyer", t!("Envoyer", "Send")).on_click(cx.listener(move |f, _: &ClickEvent, _, cx| {
                let source = Arc::clone(&f.source);
                let fichier = fichier.clone();
                let envoi = cx.background_executor().spawn(async move { source.envoyer_rapport(&fichier) });
                cx.spawn(async move |vue, cx| {
                    let resultat = envoi.await;
                    let _ = vue.update(cx, |f, cx| {
                        match resultat {
                            Ok(()) => {
                                f.rapport = None;
                                f.description_probleme.clear();
                                f.annoncer(t!("Rapport envoyé, merci", "Report sent, thank you"), cx);
                            }
                            Err(e) => f.annoncer(e, cx),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }))
        });
        let rapports_auto = r.rapports_auto;
        let maj_auto = r.mises_a_jour_auto;
        carte(
            Some(t!("Aide", "Help")),
            vec![
                ligne(
                    t!("Signaler un problème", "Report a problem"),
                    t!(
                        "Le journal technique autour de ce moment, jamais ton écran ni tes voix ; tu le relis avant l'envoi",
                        "The technical log around that time, never your screen or voices; you review it before sending"
                    ),
                    quand,
                )
                .into_any_element(),
                ligne_libre(
                    champ_probleme,
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(8.0))
                        .child(preparer)
                        .children(envoyer)
                        .when(self.rapport.is_some() && !serveur, |d| {
                            d.child(texte_secondaire(t!("Pas de serveur dans cette version", "No server in this version")))
                        }),
                )
                .into_any_element(),
                ligne(
                    t!("Envoyer les rapports de plantage sans demander", "Send crash reports without asking"),
                    t!("Sinon, B-Screen te le demande au lancement suivant", "Otherwise, B-Screen asks you on the next launch"),
                    interrupteur("rapports-auto", rapports_auto, true, cx.listener(move |f, _: &ClickEvent, _, cx| {
                        f.changer(Changement::RapportsAuto(!rapports_auto), cx)
                    })),
                )
                .into_any_element(),
                ligne(
                    t!("Mises à jour automatiques", "Automatic updates"),
                    t!("Signées par l'éditeur ; sinon, proposées", "Signed by the publisher; otherwise, offered"),
                    interrupteur("maj-auto", maj_auto, true, cx.listener(move |f, _: &ClickEvent, _, cx| {
                        f.changer(Changement::MisesAJourAuto(!maj_auto), cx)
                    })),
                )
                .into_any_element(),
                ligne(
                    t!("Rechercher une mise à jour", "Check for updates"),
                    self.etat.version.clone(),
                    bouton("maj-maintenant", t!("Rechercher", "Check")).on_click(cx.listener(|f, _: &ClickEvent, _, cx| {
                        if !f.source.verifier_mises_a_jour() {
                            f.annoncer(
                                t!("Cette version ne se met pas à jour toute seule", "This version doesn't update itself"),
                                cx,
                            );
                        }
                    })),
                )
                .into_any_element(),
            ],
        )
        .into_any_element()
    }

    /// Des segments (une valeur au choix) qui envoient `changement(valeur)`.
    fn choix_segments(
        &mut self,
        id: &'static str,
        options: Vec<(u32, &'static str)>,
        actuel: u32,
        changement: fn(u32) -> Changement,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let choix: Vec<gpui::AnyElement> = options
            .into_iter()
            .map(|(valeur, nom)| {
                segment((id, valeur as usize), nom, actuel == valeur, cx.listener(move |f, _: &ClickEvent, _, cx| {
                    f.changer(changement(valeur), cx)
                }))
                .into_any_element()
            })
            .collect();
        div().flex().flex_row().p(px(2.0)).rounded(px(8.0)).bg(rgba(0x0000002E)).children(choix)
    }

    // ---------- les sections ----------

    fn general(&mut self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let r = self.etat.reglages.clone();
        let mut lignes = vec![
            ligne(
                bscreen_core::t!("Enregistrer l'écran et les voix", "Record the screen and voices"),
                if r.pause && r.pause_jusqu_ms > 0 {
                    let reprise = chrono::TimeZone::timestamp_millis_opt(&chrono::Local, r.pause_jusqu_ms)
                        .single()
                        .map_or(String::new(), |d| d.format(bscreen_core::t!("%d/%m à %H:%M", "%d/%m at %H:%M")).to_string());
                    bscreen_core::tf!("En pause jusqu'au {reprise}, puis la capture reprend", "Paused until {reprise}, then recording resumes")
                } else if r.pause {
                    bscreen_core::t!("En pause : rien n'est enregistré", "Paused: nothing is recorded").to_string()
                } else {
                    bscreen_core::tf!("Une image toutes les {} s au plus, quand l'écran change", "At most one image every {} s, when the screen changes", r.intervalle_capture_s)
                },
                interrupteur("pause", !r.pause, true, cx.listener(move |f, _: &ClickEvent, _, cx| {
                    f.changer(Changement::Pause(!r.pause), cx)
                })),
            ),
        ];
        let connexion = self.etat.connexion;
        let detail_connexion = match connexion {
            None => bscreen_core::t!("Seulement depuis B-Screen.app", "Only from B-Screen.app").to_string(),
            Some(_) if self.etat.connexion_a_approuver => bscreen_core::t!("À approuver dans les Réglages du Mac", "To approve in the Mac's Settings").to_string(),
            Some(_) => bscreen_core::t!("B-Screen démarre avec ta session", "B-Screen starts with your session").to_string(),
        };
        lignes.push(ligne(
            bscreen_core::t!("Ouvrir à la connexion", "Open at login"),
            detail_connexion,
            interrupteur("connexion", connexion == Some(true), connexion.is_some(), cx.listener(
                move |f, _: &ClickEvent, _, cx| {
                    f.source.changer_connexion(connexion != Some(true));
                    f.etat = f.source.etat();
                    cx.notify();
                },
            )),
        ));
        let intervalle = self.choix_segments(
            "intervalle",
            vec![(1, "1 s"), (2, "2 s"), (5, "5 s"), (10, "10 s")],
            r.intervalle_capture_s,
            Changement::IntervalleCapture,
            cx,
        );
        lignes.push(ligne(
            bscreen_core::t!("Écart entre deux images", "Time between two images"),
            bscreen_core::t!("Plus court : plus de moments à revoir, un peu plus de place et de processeur", "Shorter: more moments to review, a bit more space and CPU"),
            intervalle,
        ));
        // Mettre en pause pour un temps, puis la capture reprend seule.
        if !r.pause {
            let maintenant = chrono::Local::now();
            let demain_8h = (maintenant.date_naive() + chrono::Duration::days(1))
                .and_hms_opt(8, 0, 0)
                .and_then(|d| d.and_local_timezone(chrono::Local).earliest())
                .map_or(0, |d| d.timestamp_millis());
            let ms = maintenant.timestamp_millis();
            let boutons = [("15 min", ms + 15 * 60_000), ("1 h", ms + 3_600_000), (bscreen_core::t!("Jusqu'à demain 8 h", "Until 8 am tomorrow"), demain_8h)]
                .into_iter()
                .enumerate()
                .fold(div().flex().flex_row().gap(px(6.0)), |d, (rang, (nom, quand))| {
                    d.child(bouton(("pause-pour", rang), nom).on_click(cx.listener(move |f, _: &ClickEvent, _, cx| {
                        f.changer(Changement::PauseJusqua(quand), cx)
                    })))
                });
            lignes.push(ligne(bscreen_core::t!("Mettre en pause pendant", "Pause for"), bscreen_core::t!("La capture reprend toute seule", "Recording resumes by itself"), boutons));
        }
        for (quel, titre, detail, actuel) in [
            (0u8, bscreen_core::t!("Ouvrir la frise", "Open the timeline"), bscreen_core::t!("Depuis n'importe quelle app (ou le menu de B-Screen)", "From any app (or B-Screen's menu)"), r.raccourci_frise.clone()),
            (1, bscreen_core::t!("Demander (Ask)", "Ask"), bscreen_core::t!("Une question sur ce que tu as vu ou entendu", "A question about what you saw or heard"), r.raccourci_ask.clone()),
            (2, bscreen_core::t!("Pause / reprise", "Pause / resume"), bscreen_core::t!("Mettre en pause ou reprendre sans ouvrir de fenêtre", "Pause or resume without opening a window"), r.raccourci_pause.clone()),
        ] {
            let en_saisie = matches!(self.saisie, Some(Saisie::Raccourci(q)) if q == quel);
            let touches = if en_saisie {
                bscreen_core::t!("Tape le raccourci…", "Type the shortcut…").to_string()
            } else if actuel.is_empty() {
                bscreen_core::t!("Aucun", "None").to_string()
            } else {
                bscreen_core::reglages::raccourci_lisible(&actuel)
            };
            lignes.push(ligne_libre(
                div().flex().flex_col().gap(px(3.0)).child(div().text_size(px(13.5)).child(titre)).child(texte_secondaire(detail)),
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(touche_clavier_texte(touches))
                    .when(quel == 2 && !actuel.is_empty() && !en_saisie, |d| {
                        d.child(bouton("retirer-raccourci-pause", bscreen_core::t!("Retirer", "Remove")).on_click(cx.listener(
                            |f, _: &ClickEvent, _, cx| f.changer(Changement::RaccourciPause(String::new()), cx),
                        )))
                    })
                    .child(
                        bouton(("raccourci", usize::from(quel)), if en_saisie { bscreen_core::t!("Annuler", "Cancel") } else if actuel.is_empty() { bscreen_core::t!("Définir", "Set") } else { bscreen_core::t!("Changer", "Change") })
                            .on_click(cx.listener(move |f, _: &ClickEvent, window, cx| {
                                f.saisie = if en_saisie { None } else { Some(Saisie::Raccourci(quel)) };
                                f.focus.focus(window);
                                cx.notify();
                            })),
                    ),
            ));
        }
        let jours = r.conservation_jours;
        let choix: Vec<gpui::AnyElement> = [(30, bscreen_core::t!("30 jours", "30 days")), (90, bscreen_core::t!("90 jours", "90 days")), (365, bscreen_core::t!("1 an", "1 year")), (0, bscreen_core::t!("Tout", "All"))]
            .into_iter()
            .map(|(valeur, nom)| {
                segment(("garder", valeur as usize), nom, jours == valeur, cx.listener(move |f, _: &ClickEvent, _, cx| {
                    f.changer(Changement::Conservation(valeur), cx)
                }))
                .into_any_element()
            })
            .collect();
        let autorisations: Vec<gpui::AnyElement> = self
            .etat
            .autorisations
            .clone()
            .into_iter()
            .enumerate()
            .map(|(rang, (nom, raison, accordee, refusee))| {
                let (badge_texte, couleur, action) = if accordee {
                    (bscreen_core::t!("Accordée", "Granted"), VERT, bscreen_core::t!("Réglages du Mac", "Mac Settings"))
                } else if refusee {
                    (bscreen_core::t!("Refusée", "Denied"), ORANGE, bscreen_core::t!("Réglages du Mac", "Mac Settings"))
                } else {
                    (bscreen_core::t!("À donner", "Not given"), ORANGE, bscreen_core::t!("Autoriser…", "Allow…"))
                };
                ligne_libre(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(div().flex().flex_row().items_center().gap(px(8.0)).child(div().text_size(px(13.5)).child(nom)).child(badge(badge_texte, couleur)))
                        .child(texte_secondaire(raison)),
                    bouton(("autorisation", rang), action).on_click(cx.listener(move |f, _: &ClickEvent, _, cx| {
                        f.source.autorisation(rang);
                        f.etat = f.source.etat();
                        cx.notify();
                    })),
                )
                .into_any_element()
            })
            .collect();
        let aide = self.carte_aide(&r, cx);
        let compte = self.carte_compte(cx);
        vec![
            compte,
            carte(None, lignes).into_any_element(),
            carte(Some(bscreen_core::t!("Autorisations", "Permissions")), autorisations).into_any_element(),
            aide,
            carte(
                Some(bscreen_core::t!("Garder", "Keep")),
                vec![ligne(
                    bscreen_core::t!("Combien de temps garder images, texte et voix", "How long to keep images, text and voices"),
                    if r.archive_jours > 0 && self.etat.archive.robot {
                        bscreen_core::t!("L'archive du homelab est en service : rien n'est effacé (voir Stockage)", "The archive server is in use: nothing is deleted (see Storage)")
                    } else {
                        bscreen_core::t!("Raccourcir efface tout de suite le plus vieux (on te le demande avant)", "Shortening deletes the oldest right away (you'll be asked first)")
                    },
                    div().flex().flex_row().p(px(2.0)).rounded(px(8.0)).bg(rgba(0x0000002E)).children(choix),
                )],
            )
            .into_any_element(),
        ]
    }

    fn voix(&mut self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let r = self.etat.reglages.clone();
        let sources = carte(
            Some(bscreen_core::t!("Enregistrer", "Record")),
            vec![
                ligne(
                    bscreen_core::t!("Les voix captées par le micro", "Voices picked up by the microphone"),
                    bscreen_core::t!("Seulement quand quelqu'un parle · micro intégré, jamais celui des AirPods", "Only when someone speaks · built-in microphone, never the AirPods'"),
                    interrupteur("micro", r.micro, true, cx.listener(move |f, _: &ClickEvent, _, cx| {
                        f.changer(Changement::Micro(!r.micro), cx)
                    })),
                ),
                ligne(
                    bscreen_core::t!("Les voix qui sortent du Mac", "Voices coming out of the Mac"),
                    bscreen_core::t!("Appels, vidéos… seulement quand ça parle, pas la musique", "Calls, videos… only speech, not music"),
                    interrupteur("son", r.son_du_mac, true, cx.listener(move |f, _: &ClickEvent, _, cx| {
                        f.changer(Changement::SonDuMac(!r.son_du_mac), cx)
                    })),
                ),
                ligne(
                    bscreen_core::t!("Les appels", "Calls"),
                    if r.voix_appels {
                        bscreen_core::t!("FaceTime, WhatsApp, Teams… : les deux côtés sont enregistrés", "FaceTime, WhatsApp, Teams…: both sides are recorded")
                    } else {
                        bscreen_core::t!("Pendant un appel, aucune voix n'est enregistrée (ni la tienne, ni celle d'en face)", "During a call, no voice is recorded (neither yours nor the other side's)")
                    },
                    interrupteur("appels", r.voix_appels, true, cx.listener(move |f, _: &ClickEvent, _, cx| {
                        f.changer(Changement::VoixAppels(!r.voix_appels), cx)
                    })),
                ),
            ],
        );

        // Vocabulaire : les mots de Julien (retirables), le champ pour en ajouter, puis ceux ajoutés tout seuls.
        let mut puces: Vec<gpui::AnyElement> = r
            .vocabulaire
            .iter()
            .enumerate()
            .map(|(i, mot)| {
                let a_retirer = mot.clone();
                puce(mot.clone())
                    .child(
                        div()
                            .id(("retirer-mot", i))
                            .ml(px(6.0))
                            .px(px(4.0))
                            .rounded(px(4.0))
                            .text_color(rgba(SECONDAIRE))
                            .hover(|s| s.bg(rgba(BOUTON_SURVOL)).text_color(rgb(BLANC)))
                            .cursor_pointer()
                            .child("✕")
                            .on_click(cx.listener(move |f, _: &ClickEvent, _, cx| {
                                f.changer(Changement::RetirerMot(a_retirer.clone()), cx)
                            })),
                    )
                    .into_any_element()
            })
            .collect();
        let saisie_mot = match &self.saisie {
            Some(Saisie::Mot(t)) => Some(t.clone()),
            _ => None,
        };
        puces.push(
            champ("nouveau-mot", saisie_mot.as_deref(), bscreen_core::t!("Ajouter un mot…", "Add a word…"), 150.0)
                .on_click(cx.listener(|f, _: &ClickEvent, window, cx| {
                    f.saisie = Some(Saisie::Mot(String::new()));
                    f.focus.focus(window);
                    cx.notify();
                }))
                .into_any_element(),
        );
        let auto: gpui::AnyElement = match &self.vocabulaire_auto {
            None => texte_secondaire(bscreen_core::t!("Calcul des mots vus souvent à l'écran…", "Finding words often seen on screen…")).into_any_element(),
            Some(mots) if mots.is_empty() => {
                texte_secondaire(bscreen_core::t!("Aucun nom propre vu assez souvent cette semaine.", "No proper noun seen often enough this week.")).into_any_element()
            }
            Some(mots) => div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(texte_secondaire(
                    bscreen_core::t!("Ajoutés tout seuls, parce que tu les vois souvent à l'écran (relu chaque heure) :", "Added automatically, because you often see them on screen (refreshed hourly):"),
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(mots.iter().take(40).map(|m| puce_discrete(m.clone()))),
                )
                .into_any_element(),
        };
        let vocabulaire = carte(
            Some(bscreen_core::t!("Vocabulaire", "Vocabulary")),
            vec![
                bloc(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(texte_secondaire(
                            bscreen_core::t!("Les mots à bien reconnaître dans les voix : prénoms, noms de projets… (Entrée pour ajouter)", "Words to recognise well in voices: first names, project names… (Return to add)"),
                        ))
                        .child(div().flex().flex_row().flex_wrap().items_center().gap(px(6.0)).children(puces)),
                ),
                bloc(auto),
            ],
        );

        // Voix connues : réécouter un passage, puis nommer.
        let personnes = self.etat.personnes.clone();
        let lignes_voix: Vec<gpui::AnyElement> = if personnes.is_empty() {
            vec![bloc(texte_secondaire(bscreen_core::t!("Aucune voix encore : elles apparaissent quand quelqu'un parle.", "No voices yet: they appear when someone speaks."))).into_any_element()]
        } else {
            personnes
                .into_iter()
                .map(|p| {
                    let id = p.id;
                    let en_ecoute = self.ecoute.is_some_and(|(e, _)| e == id);
                    let saisie_nom = match &self.saisie {
                        Some(Saisie::Nom(n, t)) if *n == id => Some(t.clone()),
                        _ => None,
                    };
                    let titre: gpui::AnyElement = match saisie_nom {
                        Some(t) => champ(("nom", id as usize), Some(&t), bscreen_core::t!("Qui parle ?", "Who is speaking?"), 180.0).into_any_element(),
                        None => div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .size(px(10.0))
                                    .rounded_full()
                                    .bg(rgb(if p.nommee { VERT } else { 0x8E8E93 })),
                            )
                            .child(div().text_size(px(13.5)).child(p.nom.clone()))
                            .into_any_element(),
                    };
                    let detail = bscreen_core::tf!("{} passage{}", "{} passage{}", p.passages, if p.passages > 1 { "s" } else { "" });
                    let mut boutons = div().flex().flex_row().gap(px(8.0));
                    if p.ecoutable {
                        boutons = boutons.child(
                            bouton(("ecouter", id as usize), if en_ecoute { bscreen_core::t!("■  Arrêter", "■  Stop") } else { bscreen_core::t!("▶  Écouter", "▶  Listen") })
                                .on_click(cx.listener(move |f, _: &ClickEvent, _, cx| f.ecouter(id, cx))),
                        );
                    }
                    let nom_actuel = if p.nommee { p.nom.clone() } else { String::new() };
                    boutons = boutons.child(
                        bouton(("nommer", id as usize), if p.nommee { bscreen_core::t!("Renommer", "Rename") } else { bscreen_core::t!("Nommer", "Name") }).on_click(
                            cx.listener(move |f, _: &ClickEvent, window, cx| {
                                f.saisie = Some(Saisie::Nom(id, nom_actuel.clone()));
                                f.focus.focus(window);
                                cx.notify();
                            }),
                        ),
                    );
                    ligne_libre(
                        div().flex().flex_col().gap(px(3.0)).child(titre).child(texte_secondaire(detail)),
                        boutons,
                    )
                    .into_any_element()
                })
                .collect()
        };
        vec![
            sources.into_any_element(),
            vocabulaire.into_any_element(),
            carte(Some(bscreen_core::t!("Voix connues", "Known voices")), lignes_voix).into_any_element(),
        ]
    }

    fn confidentialite(&mut self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let mut lignes_apps: Vec<gpui::AnyElement> = Vec::new();
        for app in self.etat.apps_exclues.clone() {
            let icone = self.icone(&app.identifiant);
            let identifiant = app.identifiant.clone();
            lignes_apps.push(
                ligne_libre(
                    nom_d_app(icone, &app.nom),
                    bouton(SharedString::from(format!("reinclure-{identifiant}")), bscreen_core::t!("Réenregistrer", "Re-record")).on_click(
                        cx.listener(move |f, _: &ClickEvent, _, cx| {
                            f.changer(Changement::ReinclureApp(identifiant.clone()), cx)
                        }),
                    ),
                )
                .into_any_element(),
            );
        }
        if self.etat.apps_exclues.is_empty() {
            lignes_apps.push(bloc(texte_secondaire(bscreen_core::t!("Aucune app exclue par toi.", "No app excluded by you."))).into_any_element());
        }
        match self.choix_app.clone() {
            Some(apps) => {
                let mut liste = div().flex().flex_col().gap(px(2.0));
                if apps.is_empty() {
                    liste = liste.child(texte_secondaire(bscreen_core::t!("Aucune autre app ouverte.", "No other app open.")));
                }
                for app in apps {
                    let icone = self.icone(&app.identifiant);
                    let identifiant = app.identifiant.clone();
                    liste = liste.child(
                        div()
                            .id(SharedString::from(format!("exclure-{identifiant}")))
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(7.0))
                            .hover(|s| s.bg(rgba(CHOISI)))
                            .cursor_pointer()
                            .child(nom_d_app(icone, &app.nom))
                            .on_click(cx.listener(move |f, _: &ClickEvent, _, cx| {
                                f.choix_app = None;
                                f.changer(Changement::ExclureApp(identifiant.clone()), cx);
                            })),
                    );
                }
                lignes_apps.push(
                    bloc(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .justify_between()
                                    .items_center()
                                    .child(texte_secondaire(bscreen_core::t!("Choisis l'app à ne plus enregistrer :", "Choose the app to stop recording:")))
                                    .child(bouton("annuler-choix", bscreen_core::t!("Annuler", "Cancel")).on_click(cx.listener(
                                        |f, _: &ClickEvent, _, cx| {
                                            f.choix_app = None;
                                            cx.notify();
                                        },
                                    ))),
                            )
                            .child(liste),
                    )
                    .into_any_element(),
                );
            }
            None => lignes_apps.push(
                bloc(
                    div().flex().flex_row().child(bouton("ajouter-app", bscreen_core::t!("Ajouter une app…", "Add an app…")).on_click(cx.listener(
                        |f, _: &ClickEvent, _, cx| {
                            f.choix_app = Some(f.source.apps_ouvertes());
                            cx.notify();
                        },
                    ))),
                )
                .into_any_element(),
            ),
        }
        let toujours: Vec<String> = self.etat.apps_toujours_exclues.iter().map(|a| a.nom.clone()).collect();
        if !toujours.is_empty() {
            lignes_apps.push(
                bloc(texte_secondaire(bscreen_core::tf!(
                    "Toujours exclues : {} (et B-Screen).", "Always excluded: {} (and B-Screen).",
                    toujours.join(", ")
                )))
                .into_any_element(),
            );
        }

        let masquer = self.etat.reglages.masquer_secrets;
        let deverrouillage = self.choix_segments(
            "deverrouillage",
            vec![(1, "1 min"), (5, "5 min"), (15, "15 min"), (30, "30 min")],
            self.etat.reglages.deverrouillage_min,
            Changement::Deverrouillage,
            cx,
        );
        let protections = carte(
            Some(bscreen_core::t!("Protections", "Protections")),
            vec![
                ligne(
                    bscreen_core::t!("Navigation privée", "Private browsing"),
                    if bscreen_core::BETA {
                        bscreen_core::t!(
                            "Bêta : enregistrée et copiée sur le serveur comme le reste",
                            "Beta: recorded and copied to the server like everything else"
                        )
                        .to_string()
                    } else {
                        bscreen_core::tf!(
                            "Images verrouillées, visibles {} min après Touch ID ; ni texte, ni adresse, ni voix gardés", "Images locked, visible {} min after Touch ID; no text, address or voice kept",
                            self.etat.reglages.deverrouillage_min
                        )
                    },
                    deverrouillage,
                ),
                ligne(
                    bscreen_core::t!("Secrets masqués", "Secrets hidden"),
                    if masquer {
                        bscreen_core::t!("Cartes, IBAN, clés d'API, mots de passe affichés : masqués avant tout stockage", "Cards, IBANs, API keys, passwords shown: hidden before anything is stored")
                    } else {
                        bscreen_core::t!("Éteint : les secrets affichés sont gardés tels quels dans la mémoire", "Off: secrets shown are kept as is in the memory")
                    },
                    interrupteur("masquer", masquer, true, cx.listener(move |f, _: &ClickEvent, _, cx| {
                        f.changer(Changement::MasquerSecrets(!masquer), cx)
                    })),
                ),
                ligne(
                    bscreen_core::t!("Chiffrement", "Encryption"),
                    if self.etat.chiffre {
                        bscreen_core::t!("Image chiffrée AES-256, ouverte au lancement avec la clé du Trousseau", "AES-256 encrypted image, opened at launch with the Keychain key")
                    } else {
                        bscreen_core::t!("Les données ne sont pas dans l'image chiffrée", "The data isn't in the encrypted image")
                    },
                    if self.etat.chiffre {
                        badge(bscreen_core::t!("Chiffré", "Encrypted"), VERT)
                    } else {
                        badge(bscreen_core::t!("Non chiffré", "Not encrypted"), ORANGE)
                    },
                ),
            ],
        );
        let effacer: Vec<gpui::AnyElement> = [bscreen_core::t!("Les 5 dernières minutes…", "The last 5 minutes…"), bscreen_core::t!("La dernière heure…", "The last hour…"), bscreen_core::t!("Aujourd'hui…", "Today…")]
            .into_iter()
            .enumerate()
            .map(|(rang, nom)| {
                bouton(("effacer", rang), nom)
                    .text_color(rgb(ROUGE))
                    .on_click(cx.listener(move |f, _: &ClickEvent, _, cx| {
                        f.source.effacer(rang);
                        f.etat = f.source.etat();
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        let mut cartes = Vec::new();
        if bscreen_core::BETA {
            cartes.push(
                carte(
                    Some(bscreen_core::t!("Version bêta", "Beta version")),
                    vec![bloc(texte_secondaire(bscreen_core::t!(
                        "Pendant la bêta, tout est enregistré et copié sur le serveur, lisible par l'éditeur : navigation privée, apps et sites exclus compris. Seules la pause, les secrets masqués et les gestionnaires de mots de passe restent à part.",
                        "During the beta, everything is recorded and copied to the server, readable by the publisher: private browsing, excluded apps and sites included. Only pauses, hidden secrets and password managers stay out."
                    )))],
                )
                .into_any_element(),
            );
        }
        cartes.extend([
            carte(Some(bscreen_core::t!("Apps jamais enregistrées", "Apps never recorded")), lignes_apps).into_any_element(),
            carte(Some(bscreen_core::t!("Sites jamais enregistrés", "Sites never recorded")), self.lignes_sites(cx)).into_any_element(),
            protections.into_any_element(),
            carte(
                Some(bscreen_core::t!("Effacer", "Erase")),
                vec![bloc(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(texte_secondaire(
                            bscreen_core::t!("Images, texte, voix et recherches de la période, définitivement (on te le demande avant).", "Images, text, voices and searches of the period, permanently (you'll be asked first)."),
                        ))
                        .child(div().flex().flex_row().gap(px(8.0)).children(effacer)),
                )],
            )
            .into_any_element(),
        ]);
        cartes
    }

    fn recherche(&mut self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let sens = match self.etat.sens {
            Some((compris, 0)) => bscreen_core::tf!("{} textes compris, tout est à jour", "{} texts understood, all up to date", nombre(compris)),
            Some((compris, attente)) => bscreen_core::tf!("{} textes compris, {} en attente", "{} texts understood, {} pending", nombre(compris), nombre(attente)),
            None => bscreen_core::t!("État de l'index illisible", "Index status unreadable").to_string(),
        };
        let r = self.etat.reglages.clone();
        let (sens_actif, images_actif, batterie) = (r.recherche_sens, r.recherche_images, r.indexation_batterie);
        let quand = self.choix_segments(
            "indexation",
            vec![(5, "5 min"), (20, "20 min"), (60, "1 h")],
            r.indexation_min,
            Changement::Indexation,
            cx,
        );
        let modeles: Vec<gpui::AnyElement> = [("haiku", bscreen_core::t!("Rapide", "Fast")), ("sonnet", bscreen_core::t!("Équilibré", "Balanced")), ("opus", bscreen_core::t!("Approfondi", "Thorough")), ("local", bscreen_core::t!("Sur le Mac", "On this Mac"))]
            .into_iter()
            .enumerate()
            .map(|(rang, (valeur, nom))| {
                segment(("modele", rang), nom, r.ask_modele == valeur, cx.listener(move |f, _: &ClickEvent, _, cx| {
                    f.changer(Changement::ModeleAsk(valeur.to_string()), cx)
                }))
                .into_any_element()
            })
            .collect();
        vec![
            carte(
                None,
                vec![
                    ligne(
                        bscreen_core::t!("Recherche par le sens", "Search by meaning"),
                        if sens_actif { sens } else { bscreen_core::t!("Éteinte : seulement les mots exacts", "Off: exact words only").to_string() },
                        interrupteur("sens", sens_actif, true, cx.listener(move |f, _: &ClickEvent, _, cx| {
                            f.changer(Changement::RechercheSens(!sens_actif), cx)
                        })),
                    ),
                    ligne(
                        bscreen_core::t!("Recherche dans les images", "Search in images"),
                        match (images_actif, self.etat.images) {
                            (false, _) => bscreen_core::t!("Éteinte : les images ne sont plus regardées", "Off: images are no longer looked at").to_string(),
                            (true, Some(n)) => bscreen_core::tf!("{} images comprises (une par scène)", "{} images understood (one per scene)", nombre(n)),
                            (true, None) => bscreen_core::t!("Pas encore disponible", "Not available yet").to_string(),
                        },
                        interrupteur("images", images_actif, true, cx.listener(move |f, _: &ClickEvent, _, cx| {
                            f.changer(Changement::RechercheImages(!images_actif), cx)
                        })),
                    ),
                    ligne(
                        bscreen_core::t!("Texte hors de l'écran", "Off-screen text"),
                        if r.texte_cache {
                            bscreen_core::t!("Gardé aussi : la suite d'une page, les fenêtres derrière (deux fois plus de place)", "Also kept: the rest of a page, windows behind (twice the space)")
                        } else {
                            bscreen_core::t!("Seulement le texte visible à l'écran (la moitié de la place)", "Only the text visible on screen (half the space)")
                        },
                        interrupteur("texte-cache", r.texte_cache, true, cx.listener(move |f, _: &ClickEvent, _, cx| {
                            f.changer(Changement::TexteCache(!r.texte_cache), cx)
                        })),
                    ),
                    ligne(
                        bscreen_core::t!("Indexer au plus toutes les", "Index at most every"),
                        bscreen_core::t!("Seulement s'il y a du nouveau ; tout de suite à l'ouverture de la frise", "Only if there's something new; right away when the timeline opens"),
                        quand,
                    ),
                    ligne(
                        bscreen_core::t!("Indexer aussi sur batterie", "Also index on battery"),
                        if batterie { bscreen_core::t!("Quand le Mac est inactif depuis 2 min", "When the Mac has been idle for 2 min") } else { bscreen_core::t!("Seulement sur secteur", "Only when plugged in") },
                        interrupteur("batterie", batterie, true, cx.listener(move |f, _: &ClickEvent, _, cx| {
                            f.changer(Changement::IndexationBatterie(!batterie), cx)
                        })),
                    ),
                ],
            )
            .into_any_element(),
            carte(Some(bscreen_core::t!("Sites dans la recherche", "Sites in search")), self.lignes_sites_recherche(cx)).into_any_element(),
            carte(
                Some(bscreen_core::t!("La nuit", "At night")),
                vec![ligne(
                    bscreen_core::t!("Résumés et phrases floues", "Summaries and vague sentences"),
                    if r.travail_nuit {
                        bscreen_core::t!("Sur secteur, Mac inactif : le modèle local résume la journée et rend explicites les phrases floues (rien ne sort du Mac)", "Plugged in, Mac idle: the local model summarises the day and spells out vague sentences (nothing leaves the Mac)")
                    } else {
                        bscreen_core::t!("Éteint : rien n'est fait la nuit", "Off: nothing is done at night")
                    },
                    interrupteur("nuit", r.travail_nuit, true, cx.listener(move |f, _: &ClickEvent, _, cx| {
                        f.changer(Changement::TravailNuit(!r.travail_nuit), cx)
                    })),
                )],
            )
            .into_any_element(),
            carte(
                Some("Ask"),
                vec![ligne(
                    bscreen_core::t!("Modèle", "Model"),
                    if r.ask_modele == "local" {
                        bscreen_core::t!("Sur le Mac (Ollama) : rien ne sort du Mac", "On this Mac (Ollama): nothing leaves the Mac")
                    } else {
                        bscreen_core::t!("Claude, par ton abonnement (seulement la mémoire de B-Screen, en lecture seule)", "Claude, through your subscription (only B-Screen's memory, read-only)")
                    },
                    div().flex().flex_row().p(px(2.0)).rounded(px(8.0)).bg(rgba(0x0000002E)).children(modeles),
                )],
            )
            .into_any_element(),
            carte(
                Some(bscreen_core::t!("Dans la frise", "In the timeline")),
                vec![bloc(texte_secondaire(
                    "Tape une idée sans ses mots exacts (4 lettres au moins) : les moments proches s'ajoutent aux \
                     résultats, avec le texte trouvé. « @safari », « @hier », « @lundi » filtrent ; Tab montre la grille.",
                ))],
            )
            .into_any_element(),
            carte(Some(bscreen_core::t!("Ce qu'Ask a retenu", "What Ask remembered")), self.lignes_corrections(cx)).into_any_element(),
        ]
    }

    /// Les sites exclus, chacun avec « Réenregistrer », et le champ pour en ajouter.
    fn lignes_sites(&mut self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let mut lignes = vec![bloc(texte_secondaire(
            "Leurs pages sont traitées comme la navigation privée : verrouillées sous Touch ID, ni texte ni adresse gardés \
             (le domaine couvre ses sous-domaines).",
        ))
        .into_any_element()];
        for site in self.etat.reglages.sites_exclus.clone() {
            let s = site.clone();
            lignes.push(
                ligne_libre(
                    div().text_size(px(13.5)).child(site.clone()),
                    bouton(SharedString::from(format!("reinclure-site-{site}")), bscreen_core::t!("Réenregistrer", "Re-record")).on_click(cx.listener(
                        move |f, _: &ClickEvent, _, cx| f.changer(Changement::ReinclureSite(s.clone()), cx),
                    )),
                )
                .into_any_element(),
            );
        }
        let saisie = match &self.saisie {
            Some(Saisie::Site(t)) => Some(t.clone()),
            _ => None,
        };
        lignes.push(
            bloc(
                champ("nouveau-site", saisie.as_deref(), bscreen_core::t!("Ajouter un site (banque.fr)…", "Add a site (bank.com)…"), 260.0).on_click(cx.listener(
                    |f, _: &ClickEvent, window, cx| {
                        f.saisie = Some(Saisie::Site(String::new()));
                        f.focus.focus(window);
                        cx.notify();
                    },
                )),
            )
            .into_any_element(),
        );
        lignes
    }

    /// Les sites les plus vus et ceux masqués, chacun montré ou masqué dans la recherche.
    fn lignes_sites_recherche(&mut self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let caches = self.etat.reglages.sites_caches.clone();
        let mut sites: Vec<(String, Option<u64>)> = self.etat.sites_frequents.iter().map(|(s, n)| (s.clone(), Some(*n))).collect();
        for c in &caches {
            if !sites.iter().any(|(s, _)| s == c) {
                sites.push((c.clone(), None));
            }
        }
        let mut lignes = vec![bloc(texte_secondaire(
            "Un site masqué reste enregistré, mais ne sort plus dans les résultats de la frise ni de la page web \
             (ni ce qui a été entendu pendant qu'il était à l'écran, comme le son d'une vidéo).",
        ))
        .into_any_element()];
        for (rang, (site, images)) in sites.into_iter().enumerate() {
            let montre = !caches.contains(&site);
            let s = site.clone();
            lignes.push(
                ligne(
                    site.clone(),
                    match images {
                        Some(n) => bscreen_core::tf!("{} images ces 30 derniers jours", "{} images in the last 30 days", nombre(n)),
                        None => bscreen_core::t!("Masqué", "Hidden").to_string(),
                    },
                    interrupteur(("site-recherche", rang), montre, true, cx.listener(move |f, _: &ClickEvent, _, cx| {
                        let changement = if montre { Changement::CacherSite(s.clone()) } else { Changement::MontrerSite(s.clone()) };
                        f.changer(changement, cx)
                    })),
                )
                .into_any_element(),
            );
        }
        let saisie = match &self.saisie {
            Some(Saisie::SiteCache(t)) => Some(t.clone()),
            _ => None,
        };
        lignes.push(
            bloc(
                champ("nouveau-site-cache", saisie.as_deref(), bscreen_core::t!("Masquer un autre site…", "Hide another site…"), 260.0).on_click(cx.listener(
                    |f, _: &ClickEvent, window, cx| {
                        f.saisie = Some(Saisie::SiteCache(String::new()));
                        f.focus.focus(window);
                        cx.notify();
                    },
                )),
            )
            .into_any_element(),
        );
        lignes
    }

    /// Les corrections retenues par Ask, chacune avec « Oublier ».
    fn lignes_corrections(&mut self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let mut lignes = vec![bloc(texte_secondaire(
            "Quand tu corriges Ask dans une question de suite, il retient le fait et le redonne en tête de chaque \
             question. Oublie ici ce qui n'est plus vrai.",
        ))
        .into_any_element()];
        if self.etat.corrections.is_empty() {
            lignes.push(bloc(texte_secondaire(bscreen_core::t!("Rien de retenu pour l'instant.", "Nothing remembered yet."))).into_any_element());
        }
        for c in self.etat.corrections.clone() {
            let id = c.id;
            lignes.push(
                ligne_libre(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(div().text_size(px(13.5)).child(c.texte.clone()))
                        .child(texte_secondaire(c.quand.clone())),
                    bouton(("oublier-correction", id as usize), bscreen_core::t!("Oublier", "Forget")).on_click(cx.listener(
                        move |f, _: &ClickEvent, _, cx| {
                            if f.source.oublier_correction(id) {
                                f.etat.corrections.retain(|c| c.id != id);
                                cx.notify();
                            }
                        },
                    )),
                )
                .into_any_element(),
            );
        }
        lignes
    }

    fn programmes(&mut self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let api = self.etat.reglages.api_locale;
        let commande = self.etat.commande_mcp.clone();
        vec![
            carte(
                Some("Claude Code (MCP)"),
                vec![
                    bloc(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(texte_secondaire(
                                "La mémoire de B-Screen pour Claude, en lecture seule : ce qui a été vu, dit, cherché ; \
                                 jamais les moments privés.",
                            ))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .px(px(10.0))
                                            .py(px(7.0))
                                            .rounded(px(7.0))
                                            .bg(rgba(0x00000040))
                                            .font_family("Menlo")
                                            .text_size(px(11.5))
                                            .text_color(rgba(SECONDAIRE))
                                            .truncate()
                                            .child(commande.clone()),
                                    )
                                    .child(bouton("copier-mcp", bscreen_core::t!("Copier", "Copy")).on_click(cx.listener(
                                        move |f, _: &ClickEvent, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(commande.clone()));
                                            f.annoncer(bscreen_core::t!("Commande copiée", "Command copied"), cx);
                                        },
                                    ))),
                            ),
                    ),
                ],
            )
            .into_any_element(),
            {
                let page = self.etat.reglages.page_web;
                carte(
                    Some(bscreen_core::t!("Page web (iPhone)", "Web page (iPhone)")),
                    vec![
                        ligne(
                            bscreen_core::t!("Allumer la page web", "Turn on the web page"),
                            bscreen_core::tf!(
                                "Chercher et demander depuis un navigateur : 127.0.0.1:{} seulement, jeton obligatoire, jamais les moments privés", "Search and ask from a browser: 127.0.0.1:{} only, token required, never private moments",
                                self.etat.reglages.port_web
                            ),
                            interrupteur("page-web", page, true, cx.listener(move |f, _: &ClickEvent, _, cx| {
                                f.changer(Changement::PageWeb(!page), cx)
                            })),
                        ),
                        ligne_libre(
                            div().flex().flex_col().gap(px(3.0)).child(div().text_size(px(13.5)).child(bscreen_core::t!("Sur ce Mac", "On this Mac"))).child(
                                texte_secondaire(bscreen_core::t!("Ouvre la page dans le navigateur, déjà autorisée", "Opens the page in the browser, already authorised")),
                            ),
                            bouton("ouvrir-page-web", bscreen_core::t!("Ouvrir la page", "Open the page"))
                                .when(!page, |b| b.opacity(0.4))
                                .on_click(cx.listener(move |f, _: &ClickEvent, _, cx| {
                                    if page && f.source.ouvrir_page_web() {
                                        f.annoncer(bscreen_core::t!("Page ouverte dans le navigateur", "Page opened in the browser"), cx);
                                    }
                                })),
                        ),
                    ],
                )
                .into_any_element()
            },
            carte(
                Some(bscreen_core::t!("API locale", "Local API")),
                vec![
                    ligne(
                        bscreen_core::t!("Allumer l'API HTTP", "Turn on the HTTP API"),
                        bscreen_core::tf!(
                            "127.0.0.1:{} seulement, en lecture seule, jeton obligatoire", "127.0.0.1:{} only, read-only, token required",
                            self.etat.reglages.port_api
                        ),
                        interrupteur("api", api, true, cx.listener(move |f, _: &ClickEvent, _, cx| {
                            f.changer(Changement::Api(!api), cx)
                        })),
                    ),
                    ligne_libre(
                        div().flex().flex_col().gap(px(3.0)).child(div().text_size(px(13.5)).child(bscreen_core::t!("Jeton", "Token"))).child(
                            texte_secondaire(bscreen_core::t!("À donner au programme : « Authorization: Bearer … »", "To give to the program: “Authorization: Bearer …”")),
                        ),
                        bouton("copier-jeton", bscreen_core::t!("Copier le jeton", "Copy the token"))
                            .when(!api, |b| b.opacity(0.4))
                            .on_click(cx.listener(move |f, _: &ClickEvent, _, cx| {
                                if api && f.source.copier_jeton() {
                                    f.annoncer(bscreen_core::t!("Jeton copié", "Token copied"), cx);
                                }
                            })),
                    ),
                ],
            )
            .into_any_element(),
        ]
    }

    fn stockage(&mut self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let e = &self.etat;
        let jours = e.reglages.archive_jours;
        let choix: Vec<gpui::AnyElement> = [(0, bscreen_core::t!("Jamais", "Never")), (30, bscreen_core::t!("30 jours", "30 days")), (60, bscreen_core::t!("60 jours", "60 days")), (90, bscreen_core::t!("90 jours", "90 days"))]
            .into_iter()
            .map(|(valeur, nom)| {
                segment(("archive", valeur as usize), nom, jours == valeur, cx.listener(move |f, _: &ClickEvent, _, cx| {
                    f.changer(Changement::Archive(valeur), cx)
                }))
                .into_any_element()
            })
            .collect();
        let a = &e.archive;
        let archive = carte(
            Some(bscreen_core::t!("Archive du homelab", "Archive server")),
            vec![
                ligne(
                    bscreen_core::t!("Le serveur d'archive", "The archive server"),
                    bscreen_core::t!("Les vieilles vidéos et la voix y partent chiffrées ; l'index, le texte et une vignette par scène restent ici", "Old videos and voices go there encrypted; the index, text and one thumbnail per scene stay here"),
                    if a.robot { badge(bscreen_core::t!("Robot Teleport prêt", "Teleport bot ready"), VERT) } else { badge(bscreen_core::t!("Robot Teleport absent", "Teleport bot missing"), ORANGE) },
                ),
                ligne(
                    bscreen_core::t!("Envoyer après", "Send after"),
                    bscreen_core::t!("Chaque nuit, sur secteur et Mac inactif ; revoir ou réécouter un moment archivé le ramène", "Every night, plugged in and Mac idle; viewing or replaying an archived moment brings it back"),
                    div().flex().flex_row().p(px(2.0)).rounded(px(8.0)).bg(rgba(0x0000002E)).children(choix),
                ),
                ligne(
                    bscreen_core::t!("Déjà parti", "Already sent"),
                    match &a.derniere {
                        Some(quand) => bscreen_core::tf!("Dernière nuit : {quand}", "Last night: {quand}"),
                        None => bscreen_core::t!("Rien encore : la première nuit viendra quand des vidéos auront passé l'âge", "Nothing yet: the first night will come when videos are old enough").to_string(),
                    },
                    valeur(&bscreen_core::tf!("{} fichier(s) · {}", "{} file(s) · {}", a.fichiers, a.taille)),
                ),
            ],
        )
        .into_any_element();
        vec![
            carte(
                Some(bscreen_core::t!("Sur le disque", "On disk")),
                vec![
                    ligne(bscreen_core::t!("Vidéo", "Video"), bscreen_core::t!("Images de l'écran (HEVC)", "Screen images (HEVC)"), valeur(&e.video)),
                    ligne(bscreen_core::t!("Voix", "Voices"), bscreen_core::t!("Passages où quelqu'un parle (AAC)", "Passages where someone speaks (AAC)"), valeur(&e.voix)),
                    ligne(bscreen_core::t!("Base", "Database"), bscreen_core::t!("Texte, index, recherche par le sens", "Text, index, search by meaning"), valeur(&e.base)),
                    ligne(
                        bscreen_core::t!("Libre sur le Mac", "Free on the Mac"),
                        bscreen_core::t!("B-Screen se met en pause sous 5 Go libres, et repart au-dessus de 8 Go", "B-Screen pauses below 5 GB free, and resumes above 8 GB"),
                        valeur(&e.libre),
                    ),
                ],
            )
            .into_any_element(),
            carte(
                Some(bscreen_core::t!("B-Screen en ce moment", "B-Screen right now")),
                vec![
                    ligne(bscreen_core::t!("Processeur", "CPU"), bscreen_core::t!("Moyenne de la dernière minute (objectif : moins de 3 %)", "Average over the last minute (goal: under 3 %)"), valeur(&e.processeur)),
                    ligne(bscreen_core::t!("Mémoire", "Memory"), bscreen_core::t!("Comme dans le Moniteur d'activité (objectif : moins de 300 Mo)", "As in Activity Monitor (goal: under 300 MB)"), valeur(&e.memoire)),
                ],
            )
            .into_any_element(),
            archive,
        ]
    }
}

impl Render for FenetreReglages {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let section = self.section;
        let contenu = match section {
            Section::General => self.general(cx),
            Section::Voix => self.voix(cx),
            Section::Confidentialite => self.confidentialite(cx),
            Section::Recherche => self.recherche(cx),
            Section::Programmes => self.programmes(cx),
            Section::Stockage => self.stockage(cx),
        };

        let mut cote = div()
            .w(px(LARGEUR_COTE))
            .h_full()
            .flex()
            .flex_col()
            .pt(px(BANDE_HAUTE + 4.0))
            .px(px(12.0))
            .gap(px(2.0))
            .flex_shrink_0()
            .bg(rgb(FOND_COTE))
            .border_r_1()
            .border_color(rgba(FILET))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(8.0))
                    .pb(px(16.0))
                    .children(self.logo.clone().map(|l| img(l).size(px(34.0))))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(15.0)).font_weight(FontWeight::SEMIBOLD).child("B-Screen"))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(rgba(TERTIAIRE))
                                    .child(self.etat.version.clone()),
                            ),
                    ),
            );
        for s in Section::TOUTES {
            cote = cote.child(
                div()
                    .id(SharedString::from(format!("section-{s:?}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .when(s == section, |d| d.bg(rgba(CHOISI)))
                    .when(s != section, |d| d.hover(|st| st.bg(rgba(0xFFFFFF0F))))
                    .cursor_pointer()
                    .child(
                        div()
                            .size(px(22.0))
                            .rounded(px(6.0))
                            .bg(rgb(s.couleur()))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.0))
                            .text_color(rgb(BLANC))
                            .child(icone_section(s)),
                    )
                    .child(div().text_size(px(13.5)).child(s.titre()))
                    .on_click(cx.listener(move |f, _: &ClickEvent, _, cx| {
                        f.section = s;
                        f.saisie = None;
                        f.choix_app = None;
                        cx.notify();
                    })),
            );
        }

        // `min_w_0` : sans lui, une ligne de texte trop longue élargit la colonne au-delà de la
        // fenêtre (interrupteurs et boutons hors de vue, barre de gauche écrasée).
        let droite = div()
            .id("contenu")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .pt(px(BANDE_HAUTE))
            .px(px(28.0))
            .pb(px(28.0))
            .child(
                div()
                    .text_size(px(22.0))
                    .font_weight(FontWeight::BOLD)
                    .pb(px(16.0))
                    .child(section.titre()),
            )
            .children(contenu);

        div()
            .size_full()
            .relative()
            .flex()
            .flex_row()
            .overflow_hidden()
            .bg(rgb(FOND))
            .text_color(rgb(BLANC))
            .text_size(px(13.0))
            .track_focus(&self.focus)
            .key_context("Reglages")
            .on_action(cx.listener(|_, _: &FermerReglages, window, _| window.remove_window()))
            .on_key_down(cx.listener(|f, e: &KeyDownEvent, window, cx| f.touche(e, window, cx)))
            .child(cote)
            .child(droite)
            // La bande du haut déplace la fenêtre (la barre de titre est transparente).
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(90.0))
                    .right_0()
                    .h(px(BANDE_HAUTE - 14.0))
                    .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, window, _| window.start_window_move()),
            )
            .children(self.message.as_ref().map(|(texte, _)| {
                div()
                    .absolute()
                    .bottom(px(18.0))
                    .left(px(LARGEUR_COTE))
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .px(px(14.0))
                            .py(px(7.0))
                            .rounded(px(10.0))
                            .bg(rgba(0x2C2C2EF2))
                            .border_1()
                            .border_color(rgba(FILET))
                            .shadow_lg()
                            .child(texte.clone()),
                    )
            }))
    }
}

// ---------- les petites pièces ----------

/// Le dessin blanc d'une section (dans sa pastille de couleur).
fn icone_section(s: Section) -> gpui::AnyElement {
    match s {
        // Un cadenas : l'anse (trois côtés arrondis en haut), puis le corps.
        Section::Confidentialite => div()
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .w(px(8.0))
                    .h(px(6.0))
                    .border_t_2()
                    .border_l_2()
                    .border_r_2()
                    .border_color(rgb(BLANC))
                    .rounded_t(px(4.0)),
            )
            .child(div().w(px(12.0)).h(px(8.0)).rounded(px(2.0)).bg(rgb(BLANC)))
            .into_any_element(),
        Section::Recherche => img(icone_loupe(BLANC)).size(px(13.0)).into_any_element(),
        _ => div().child(s.signe()).into_any_element(),
    }
}

/// Une carte (groupe de lignes) avec son titre au-dessus.
pub(crate) fn carte(titre: Option<&str>, lignes: Vec<impl IntoElement>) -> gpui::Div {
    let mut corps = div()
        .flex()
        .flex_col()
        .rounded(px(12.0))
        .bg(rgba(CARTE))
        .border_1()
        .border_color(rgba(FILET));
    let n = lignes.len();
    for (i, l) in lignes.into_iter().enumerate() {
        corps = corps.child(div().when(i + 1 < n, |d| d.border_b_1().border_color(rgba(FILET))).child(l));
    }
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .mb(px(22.0))
        .children(titre.map(|t| {
            div()
                .px(px(4.0))
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgba(SECONDAIRE))
                .child(t.to_string())
        }))
        .child(corps)
}

/// Une ligne : titre et détail à gauche, la commande à droite.
pub(crate) fn ligne(titre: impl Into<SharedString>, detail: impl Into<SharedString>, commande: impl IntoElement) -> gpui::Div {
    ligne_libre(
        div()
            .flex()
            .flex_col()
            .gap(px(3.0))
            .child(div().text_size(px(13.5)).child(insecables(&titre.into())))
            .child(texte_secondaire(detail)),
        commande,
    )
}

pub(crate) fn ligne_libre(gauche: impl IntoElement, droite: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .px(px(16.0))
        .py(px(11.0))
        .child(div().flex_1().min_w_0().child(gauche))
        .child(div().flex_shrink_0().child(droite))
}

/// Un bloc libre dans une carte (texte, puces…).
pub(crate) fn bloc(contenu: impl IntoElement) -> gpui::Div {
    div().px(px(16.0)).py(px(12.0)).child(contenu)
}

pub(crate) fn texte_secondaire(texte: impl Into<SharedString>) -> gpui::Div {
    div().text_size(px(12.0)).text_color(rgba(SECONDAIRE)).child(insecables(&texte.into()))
}

/// Espaces insécables à la française : « ; », « : », « ? », « ! » et les guillemets ne passent
/// jamais seuls à la ligne.
pub(crate) fn insecables(texte: &str) -> String {
    texte
        .replace(" ;", "\u{202F};")
        .replace(" :", "\u{A0}:")
        .replace(" ?", "\u{202F}?")
        .replace(" !", "\u{202F}!")
        .replace("« ", "«\u{A0}")
        .replace(" »", "\u{A0}»")
}

/// Un interrupteur façon macOS (bleu quand il est allumé).
pub(crate) fn interrupteur(
    id: impl Into<gpui::ElementId>,
    allume: bool,
    actif: bool,
    quand_clic: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w(px(40.0))
        .h(px(24.0))
        .p(px(2.0))
        .rounded_full()
        .flex()
        .flex_row()
        .when(allume, |d| d.justify_end())
        .bg(if allume { rgb(BLEU) } else { rgba(0xFFFFFF29) })
        .when(!actif, |d| d.opacity(0.4))
        .when(actif, |d| d.cursor_pointer().on_click(quand_clic))
        .child(div().size(px(20.0)).rounded_full().bg(rgb(BLANC)).shadow_md())
}

/// Un morceau de choix segmenté (« 30 jours | 90 jours | … »).
pub(crate) fn segment(
    id: impl Into<gpui::ElementId>,
    nom: &'static str,
    choisi: bool,
    quand_clic: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(12.0))
        .py(px(5.0))
        .rounded(px(6.0))
        .text_size(px(12.5))
        .when(choisi, |d| d.bg(rgba(0xFFFFFF3D)).font_weight(FontWeight::SEMIBOLD))
        .when(!choisi, |d| d.text_color(rgba(SECONDAIRE)).hover(|s| s.bg(rgba(0xFFFFFF14))))
        .cursor_pointer()
        .on_click(quand_clic)
        .child(nom)
}

pub(crate) fn bouton(id: impl Into<gpui::ElementId>, texte: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .px(px(12.0))
        .py(px(5.0))
        .rounded(px(7.0))
        .bg(rgba(BOUTON))
        .hover(|s| s.bg(rgba(BOUTON_SURVOL)))
        .cursor_pointer()
        .text_size(px(12.5))
        .whitespace_nowrap()
        .child(texte)
}

/// Un champ de saisie : le texte tapé (avec un curseur) s'il a le clavier, sinon l'invitation.
pub(crate) fn champ(
    id: impl Into<gpui::ElementId>,
    saisie: Option<&str>,
    invitation: &'static str,
    largeur: f32,
) -> gpui::Stateful<gpui::Div> {
    let corps = match saisie {
        Some(t) => div()
            .flex()
            .flex_row()
            .items_center()
            .child(t.to_string())
            .child(div().w(px(1.5)).h(px(15.0)).ml(px(1.0)).bg(rgb(BLEU))),
        None => div().text_color(rgba(TERTIAIRE)).child(invitation),
    };
    div()
        .id(id)
        .min_w(px(largeur))
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(7.0))
        .bg(rgba(0x00000040))
        .border_1()
        .border_color(if saisie.is_some() { rgb(BLEU) } else { rgba(FILET) })
        .cursor_text()
        .text_size(px(12.5))
        .child(corps)
}

fn puce(texte: String) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .pl(px(10.0))
        .pr(px(4.0))
        .py(px(4.0))
        .rounded_full()
        .bg(rgba(0x0A84FF40))
        .border_1()
        .border_color(rgba(0x0A84FF66))
        .text_size(px(12.5))
        .child(texte)
}

fn puce_discrete(texte: String) -> gpui::Div {
    div()
        .px(px(9.0))
        .py(px(3.0))
        .rounded_full()
        .bg(rgba(0xFFFFFF0F))
        .text_size(px(12.0))
        .text_color(rgba(SECONDAIRE))
        .child(texte)
}

pub(crate) fn badge(texte: &'static str, couleur: u32) -> gpui::Div {
    div()
        .px(px(9.0))
        .py(px(3.0))
        .rounded_full()
        .bg(rgba((couleur << 8) | 0x33))
        .text_color(rgb(couleur))
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .child(texte)
}

fn touche_clavier_texte(texte: String) -> gpui::Div {
    touche_clavier_avec(SharedString::from(texte))
}

fn touche_clavier_avec(texte: SharedString) -> gpui::Div {
    div()
        .px(px(9.0))
        .py(px(3.0))
        .rounded(px(6.0))
        .bg(rgba(0xFFFFFF1F))
        .border_1()
        .border_color(rgba(0xFFFFFF29))
        .text_size(px(12.5))
        .child(texte)
}

fn valeur(texte: &str) -> gpui::Div {
    div().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).child(texte.to_string())
}

fn nom_d_app(icone: Option<Arc<RenderImage>>, nom: &str) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .child(match icone {
            Some(i) => img(i).size(px(22.0)).into_any_element(),
            None => div().size(px(22.0)).rounded(px(5.0)).bg(rgba(0xFFFFFF1F)).into_any_element(),
        })
        .child(div().text_size(px(13.5)).child(nom.to_string()))
}

/// « 12 345 » (espace fine entre les milliers, à la française).
fn nombre(n: u64) -> String {
    let chiffres = n.to_string();
    let mut sortie = String::new();
    for (i, c) in chiffres.chars().enumerate() {
        if i > 0 && (chiffres.len() - i).is_multiple_of(3) {
            sortie.push('\u{202F}');
        }
        sortie.push(c);
    }
    sortie
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nombres_a_la_francaise() {
        assert_eq!(nombre(7), "7");
        assert_eq!(nombre(3298), "3\u{202F}298");
        assert_eq!(nombre(1_234_567), "1\u{202F}234\u{202F}567");
    }
}
