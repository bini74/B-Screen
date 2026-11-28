//! L'accueil du premier lancement (28/11/2026) : langue et prénom, contrat d'utilisation, autorisations
//! de macOS, coffre chiffré et clé de secours, puis les raccourcis. Rien n'est enregistré avant la
//! fin : fermer la fenêtre en chemin quitte B-Screen.
//!
//! Comme les réglages, la fenêtre ne parle pas à macOS : tout passe par [`SourceAccueil`].

use std::sync::Arc;
use std::time::Duration;

use bscreen_core::reglages::{Changement, Reglages};
use bscreen_core::t;
use gpui::{
    App, Bounds, ClickEvent, ClipboardItem, Context, FocusHandle, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent,
    RenderImage, SharedString, Subscription, Task, TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds,
    WindowKind, WindowOptions, div, img, point, prelude::*, px, rgb, rgba, size,
};

use crate::frise::en_rendu;
use crate::reglages::{
    BLANC, BLEU, BOUTON, BOUTON_SURVOL, CARTE, FILET, FOND, ORANGE, ROUGE, SECONDAIRE, TERTIAIRE, VERT, carte, champ,
    interrupteur, ligne, segment,
};

/// La version du contrat d'utilisation : une nouvelle version le fait accepter de nouveau.
pub const VERSION_CONTRAT: u32 = 1;

/// Ce dont l'accueil a besoin, fourni par l'app (couche macOS).
pub trait SourceAccueil: Send + Sync {
    fn reglages(&self) -> Reglages;
    fn changer(&self, changement: Changement) -> bool;
    /// Le prénom du compte macOS (« Camille »), proposé d'office.
    fn prenom_du_mac(&self) -> String;
    /// Le contrat d'utilisation dans la langue de l'interface (Markdown simple).
    fn contrat(&self) -> String;
    /// Les autorisations de macOS : (nom, à quoi elle sert, accordée, refusée).
    fn autorisations(&self) -> Vec<(String, String, bool, bool)>;
    /// Demande l'autorisation `rang` (ou ouvre les Réglages du Mac).
    fn autorisation(&self, rang: usize);
    /// Crée l'image chiffrée et range sa clé dans le Trousseau ; rend la clé de secours, montrée
    /// une seule fois. Lent (quelques secondes) : appelé hors du fil principal.
    fn creer_coffre(&self) -> Result<String, String>;
    fn icone_app(&self, identifiant: &str) -> Option<bscreen_core::image::ImageBgra>;
    /// Mode d'essai : photographie la fenêtre (`vue` : la vue native) sous ce nom.
    fn photographier(&self, _vue: *mut std::ffi::c_void, _nom: &str) {}
    /// Cette version a-t-elle un serveur (et donc des comptes) ?
    fn serveur(&self) -> bool {
        false
    }
    /// Crée le compte (`inscription`) ou s'y connecte ; rend le nom de la formule. Lent : hors du
    /// fil principal.
    fn ouvrir_compte(&self, _inscription: bool, _email: &str, _mot_de_passe: &str) -> Result<String, String> {
        Err("pas de serveur".into())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Etape {
    Bienvenue,
    Contrat,
    Autorisations,
    Coffre,
    /// Le compte, après le coffre : son état est rangé dans les données chiffrées.
    Compte,
    Pret,
}

impl Etape {
    const TOUTES: [Etape; 6] = [Etape::Bienvenue, Etape::Contrat, Etape::Autorisations, Etape::Coffre, Etape::Compte, Etape::Pret];
}

/// Le compte : à ouvrir, en cours, ouvert (avec sa formule), ou refusé.
enum EtatCompte {
    AFaire,
    EnCours,
    Ouvert(String),
    Erreur(String),
}

/// Le coffre : pas encore créé, en création, créé (avec sa clé, montrée une fois), ou en échec.
enum Coffre {
    AFaire,
    EnCours,
    Cree(String),
    Echec(String),
}

pub struct Accueil {
    source: Arc<dyn SourceAccueil>,
    etape: Etape,
    focus: FocusHandle,
    prenom: String,
    contrat: String,
    contrat_accepte: bool,
    autorisations: Vec<(String, String, bool, bool)>,
    coffre: Coffre,
    cle_notee: bool,
    cle_copiee: bool,
    rapports_auto: bool,
    mises_a_jour_auto: bool,
    /// Le compte : créer (vrai) ou se connecter, l'adresse, le mot de passe, le champ qui a le clavier.
    inscription: bool,
    email: String,
    mot_de_passe: String,
    champ_mdp: bool,
    compte: EtatCompte,
    logo: Option<Arc<RenderImage>>,
    /// Ce qui démarre B-Screen une fois l'accueil fini.
    quand_fini: Option<Box<dyn FnOnce(&mut App)>>,
    fini: bool,
    _relire: Task<()>,
    _fermeture: Option<Subscription>,
}

const LARGEUR: f32 = 660.0;
const HAUTEUR: f32 = 600.0;

/// Mode d'essai : chaque étape photographiée (BSCREEN_PHOTOS), dans la langue donnée, puis B-Screen
/// s'arrête. La source d'essai ne garde rien.
pub fn essai_photos(cx: &mut App, source: Arc<dyn SourceAccueil>, langue: &str) {
    source.changer(Changement::Langue(langue.to_string()));
    let Some(fenetre) = ouvrir(cx, Arc::clone(&source), Box::new(|_| {})) else { return };
    let langue = langue.to_string();
    cx.spawn(async move |cx| {
        for etape in Etape::TOUTES {
            let _ = fenetre.update(cx, |a, _, cx| {
                a.etape = etape;
                a.contrat_accepte = etape != Etape::Contrat;
                if etape == Etape::Coffre {
                    a.coffre = Coffre::Cree("7K2QX-M9PDA-4HZRT-C1WNE-8BVJ3-YF6KS-0QMXT-P5RGD".into());
                    a.cle_notee = true;
                }
                if etape == Etape::Compte {
                    a.email = "camille@exemple.fr".into();
                    a.mot_de_passe = "motdepasse".into();
                    a.champ_mdp = true;
                }
                a.autorisations = a.source.autorisations();
                cx.notify();
            });
            cx.background_executor().timer(Duration::from_millis(1200)).await;
            let source = Arc::clone(&source);
            let _ = fenetre.update(cx, |_, window, _| {
                use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                if let Ok(poignee) = window.window_handle()
                    && let RawWindowHandle::AppKit(appkit) = poignee.as_raw()
                {
                    source.photographier(appkit.ns_view.as_ptr(), &format!("accueil-{langue}-{etape:?}"));
                }
            });
        }
        let _ = fenetre.update(cx, |a, window, _| {
            a.fini = true;
            window.remove_window();
        });
        let _ = cx.update(|cx| cx.quit());
    })
    .detach();
}

/// Ouvre l'accueil ; `quand_fini` démarre B-Screen une fois tout accepté.
pub fn ouvrir(
    cx: &mut App,
    source: Arc<dyn SourceAccueil>,
    quand_fini: Box<dyn FnOnce(&mut App)>,
) -> Option<gpui::WindowHandle<Accueil>> {
    let limites = Bounds::centered(None, size(px(LARGEUR), px(HAUTEUR)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(limites)),
        titlebar: Some(TitlebarOptions {
            title: Some("B-Screen".into()),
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
    match cx.open_window(options, |window, cx| cx.new(|cx| Accueil::new(window, cx, source, quand_fini))) {
        Ok(fenetre) => {
            cx.activate(true);
            Some(fenetre)
        }
        Err(e) => {
            tracing::error!(%e, "accueil impossible");
            cx.quit();
            None
        }
    }
}

impl Accueil {
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        source: Arc<dyn SourceAccueil>,
        quand_fini: Box<dyn FnOnce(&mut App)>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window);
        // Les autorisations se donnent dans les Réglages du Mac : relues chaque seconde.
        let relire = cx.spawn(async move |vue, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let suite = vue.update(cx, |a, cx| {
                    if a.etape == Etape::Autorisations {
                        a.autorisations = a.source.autorisations();
                        cx.notify();
                    }
                });
                if suite.is_err() {
                    break;
                }
            }
        });
        // Fermer l'accueil avant la fin : B-Screen s'arrête sans rien avoir enregistré.
        let fermeture = cx.on_release(|accueil: &mut Accueil, cx: &mut App| {
            if !accueil.fini {
                tracing::info!("accueil fermé avant la fin : B-Screen s'arrête");
                cx.quit();
            }
        });
        let r = source.reglages();
        let prenom = if r.prenom.is_empty() { source.prenom_du_mac() } else { r.prenom.clone() };
        let logo = source.icone_app(bscreen_core::IDENTIFIANT).and_then(en_rendu);
        Self {
            contrat: source.contrat(),
            autorisations: source.autorisations(),
            source,
            etape: Etape::Bienvenue,
            focus,
            prenom,
            contrat_accepte: false,
            coffre: Coffre::AFaire,
            cle_notee: false,
            cle_copiee: false,
            rapports_auto: r.rapports_auto,
            mises_a_jour_auto: r.mises_a_jour_auto,
            inscription: true,
            email: String::new(),
            mot_de_passe: String::new(),
            champ_mdp: false,
            compte: EtatCompte::AFaire,
            logo,
            quand_fini: Some(quand_fini),
            fini: false,
            _relire: relire,
            _fermeture: Some(fermeture),
        }
    }

    fn langue(&mut self, code: &str, cx: &mut Context<Self>) {
        self.source.changer(Changement::Langue(code.to_string()));
        // Le contrat change de langue avec l'interface.
        self.contrat = self.source.contrat();
        self.autorisations = self.source.autorisations();
        cx.notify();
    }

    /// L'étape suivante peut-elle commencer ?
    fn peut_continuer(&self) -> bool {
        match self.etape {
            Etape::Bienvenue => !self.prenom.trim().is_empty(),
            Etape::Contrat => self.contrat_accepte,
            Etape::Autorisations => true,
            Etape::Coffre => matches!(self.coffre, Coffre::Cree(_)) && self.cle_notee,
            Etape::Compte => matches!(self.compte, EtatCompte::Ouvert(_)),
            Etape::Pret => true,
        }
    }

    /// Les étapes de cette version (sans serveur : pas de compte).
    fn etapes(&self) -> Vec<Etape> {
        Etape::TOUTES.into_iter().filter(|e| *e != Etape::Compte || self.source.serveur()).collect()
    }

    fn ouvrir_compte(&mut self, cx: &mut Context<Self>) {
        if matches!(self.compte, EtatCompte::EnCours | EtatCompte::Ouvert(_)) || self.email.trim().is_empty() || self.mot_de_passe.is_empty() {
            return;
        }
        self.compte = EtatCompte::EnCours;
        let (source, inscription, email, mdp) = (Arc::clone(&self.source), self.inscription, self.email.clone(), self.mot_de_passe.clone());
        let travail = cx.background_executor().spawn(async move { source.ouvrir_compte(inscription, &email, &mdp) });
        cx.spawn(async move |vue, cx| {
            let resultat = travail.await;
            let _ = vue.update(cx, |a, cx| {
                a.compte = match resultat {
                    Ok(formule) => {
                        a.mot_de_passe.clear();
                        EtatCompte::Ouvert(formule)
                    }
                    Err(e) => EtatCompte::Erreur(e),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn continuer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.peut_continuer() {
            return;
        }
        match self.etape {
            Etape::Bienvenue => {
                self.source.changer(Changement::Prenom(self.prenom.trim().to_string()));
                self.etape = Etape::Contrat;
            }
            Etape::Contrat => {
                self.autorisations = self.source.autorisations();
                self.etape = Etape::Autorisations;
            }
            Etape::Autorisations => self.etape = Etape::Coffre,
            Etape::Coffre => {
                // La clé ne reste pas en mémoire plus longtemps que nécessaire.
                self.coffre = Coffre::Cree(String::new());
                self.etape = if self.source.serveur() { Etape::Compte } else { Etape::Pret };
            }
            Etape::Compte => self.etape = Etape::Pret,
            Etape::Pret => self.terminer(window, cx),
        }
        cx.notify();
    }

    fn retour(&mut self, cx: &mut Context<Self>) {
        self.etape = match self.etape {
            Etape::Bienvenue | Etape::Contrat => Etape::Bienvenue,
            Etape::Autorisations => Etape::Contrat,
            // Une fois le coffre créé, on ne revient pas en arrière.
            Etape::Coffre if matches!(self.coffre, Coffre::AFaire | Coffre::Echec(_)) => Etape::Autorisations,
            e => e,
        };
        cx.notify();
    }

    fn creer_coffre(&mut self, cx: &mut Context<Self>) {
        if matches!(self.coffre, Coffre::EnCours | Coffre::Cree(_)) {
            return;
        }
        self.coffre = Coffre::EnCours;
        let source = Arc::clone(&self.source);
        let travail = cx.background_executor().spawn(async move { source.creer_coffre() });
        cx.spawn(async move |vue, cx| {
            let resultat = travail.await;
            let _ = vue.update(cx, |a, cx| {
                a.coffre = match resultat {
                    Ok(cle) => Coffre::Cree(cle),
                    Err(e) => Coffre::Echec(e),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn terminer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.source.changer(Changement::RapportsAuto(self.rapports_auto));
        self.source.changer(Changement::MisesAJourAuto(self.mises_a_jour_auto));
        self.source.changer(Changement::AccueilFait(VERSION_CONTRAT));
        self.fini = true;
        tracing::info!("accueil fini : B-Screen démarre");
        if let Some(demarrer) = self.quand_fini.take() {
            demarrer(cx);
        }
        window.remove_window();
    }

    fn touche(&mut self, evenement: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let touche = &evenement.keystroke;
        let compte_a_ouvrir = self.etape == Etape::Compte && !matches!(self.compte, EtatCompte::Ouvert(_));
        if touche.key == "enter" {
            if compte_a_ouvrir && !self.champ_mdp {
                self.champ_mdp = true;
                cx.notify();
            } else if compte_a_ouvrir {
                self.ouvrir_compte(cx);
            } else {
                self.continuer(window, cx);
            }
            return;
        }
        if touche.key == "tab" && compte_a_ouvrir {
            self.champ_mdp = !self.champ_mdp;
            cx.notify();
            return;
        }
        if touche.modifiers.platform || touche.modifiers.control {
            return;
        }
        let texte = match self.etape {
            Etape::Bienvenue => &mut self.prenom,
            Etape::Compte if compte_a_ouvrir && self.champ_mdp => &mut self.mot_de_passe,
            Etape::Compte if compte_a_ouvrir => &mut self.email,
            _ => return,
        };
        match touche.key.as_str() {
            "backspace" => {
                texte.pop();
            }
            _ => match touche.key_char.as_ref() {
                Some(c) if !c.chars().any(char::is_control) && texte.chars().count() < 120 => texte.push_str(c),
                _ => return,
            },
        }
        if matches!(self.compte, EtatCompte::Erreur(_)) {
            self.compte = EtatCompte::AFaire;
        }
        cx.notify();
    }

    // ---------- les étapes ----------

    fn bienvenue(&mut self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let anglais = bscreen_core::langue::anglais();
        vec![
            titre(t!("Bienvenue dans B-Screen", "Welcome to B-Screen")).into_any_element(),
            paragraphe(t!(
                "B-Screen se souvient de ce que tu as vu et entendu sur ton Mac, pour que tu le retrouves : \
                 une page, un message, une phrase dite pendant un appel. Tout reste sur ton Mac, chiffré.",
                "B-Screen remembers what you saw and heard on your Mac, so you can find it again: a page, a \
                 message, something said during a call. Everything stays on your Mac, encrypted."
            ))
            .into_any_element(),
            carte(
                None,
                vec![
                    ligne(
                        t!("Langue", "Language"),
                        t!("De l'app, et des voix transcrites", "Of the app, and of transcribed voices"),
                        div()
                            .flex()
                            .flex_row()
                            .p(px(2.0))
                            .rounded(px(8.0))
                            .bg(rgba(0x00000040))
                            .child(segment("fr", "Français", !anglais, cx.listener(|a, _: &ClickEvent, _, cx| a.langue("fr", cx))))
                            .child(segment("en", "English", anglais, cx.listener(|a, _: &ClickEvent, _, cx| a.langue("en", cx)))),
                    ),
                    ligne(
                        t!("Ton prénom", "Your first name"),
                        t!("Pour qu'Ask sache qui « tu » es", "So that Ask knows who \"you\" are"),
                        champ("prenom", Some(&self.prenom), "", 180.0),
                    ),
                ],
            )
            .into_any_element(),
        ]
    }

    fn contrat(&mut self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let accepte = self.contrat_accepte;
        vec![
            titre(t!("Le contrat d'utilisation", "The licence agreement")).into_any_element(),
            div()
                .id("contrat")
                .h(px(360.0))
                .overflow_y_scroll()
                .px(px(18.0))
                .py(px(14.0))
                .rounded(px(12.0))
                .bg(rgba(CARTE))
                .border_1()
                .border_color(rgba(FILET))
                .children(markdown(&self.contrat))
                .into_any_element(),
            case(
                "accepter",
                accepte,
                t!("J'ai lu le contrat et la politique de confidentialité, et je les accepte (y compris pour les données sensibles que j'enregistre)", "I have read and accept the agreement and the privacy policy (including for sensitive data I record)"),
                cx.listener(move |a, _: &ClickEvent, _, cx| {
                    a.contrat_accepte = !accepte;
                    cx.notify();
                }),
            )
            .into_any_element(),
        ]
    }

    fn autorisations(&mut self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let lignes: Vec<_> = self
            .autorisations
            .iter()
            .enumerate()
            .map(|(rang, (nom, usage, accordee, refusee))| {
                let commande = if *accordee {
                    pastille(t!("Accordée", "Granted"), VERT).into_any_element()
                } else {
                    div()
                        .id(("autoriser", rang))
                        .px(px(12.0))
                        .py(px(5.0))
                        .rounded(px(7.0))
                        .bg(rgb(BLEU))
                        .cursor_pointer()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(if *refusee { t!("Ouvrir les Réglages", "Open Settings") } else { t!("Autoriser", "Allow") })
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, _| a.source.autorisation(rang)))
                        .into_any_element()
                };
                ligne(nom.clone(), usage.clone(), commande)
            })
            .collect();
        let ecran = self.autorisations.first().is_some_and(|(_, _, accordee, _)| *accordee);
        vec![
            titre(t!("Les autorisations de macOS", "macOS permissions")).into_any_element(),
            paragraphe(t!(
                "macOS demande ton accord pour chacune. L'enregistrement de l'écran est indispensable ; \
                 les autres se donnent aussi plus tard, dans les réglages de B-Screen.",
                "macOS asks for your consent for each one. Screen recording is required; the others can \
                 also be given later, in B-Screen's settings."
            ))
            .into_any_element(),
            carte(None, lignes).into_any_element(),
            paragraphe(if ecran {
                t!(
                    "Si l'écran reste noir dans la frise, quitte et rouvre B-Screen : macOS applique parfois \
                     l'autorisation au lancement suivant.",
                    "If the timeline stays black, quit and reopen B-Screen: macOS sometimes applies the \
                     permission on the next launch."
                )
            } else {
                t!(
                    "Sans l'enregistrement de l'écran, B-Screen ne verra rien. Tu pourras continuer, et \
                     l'autoriser ensuite.",
                    "Without screen recording, B-Screen will see nothing. You can continue, and allow it \
                     afterwards."
                )
            })
            .into_any_element(),
        ]
    }

    fn coffre(&mut self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let mut elements = vec![
            titre(t!("Ton coffre chiffré", "Your encrypted vault")).into_any_element(),
            paragraphe(t!(
                "Tout ce que B-Screen enregistre est rangé dans une image disque chiffrée (AES-256). Sa clé \
                 est gardée dans ton Trousseau ; une clé de secours te sera montrée une seule fois.",
                "Everything B-Screen records is stored in an encrypted disk image (AES-256). Its key is \
                 kept in your Keychain; a recovery key will be shown to you only once."
            ))
            .into_any_element(),
        ];
        match &self.coffre {
            Coffre::AFaire | Coffre::Echec(_) => {
                if let Coffre::Echec(e) = &self.coffre {
                    elements.push(
                        div()
                            .mb(px(12.0))
                            .text_color(rgb(ROUGE))
                            .child(format!("{} {e}", t!("Le coffre n'a pas pu être créé :", "The vault could not be created:")))
                            .into_any_element(),
                    );
                }
                elements.push(
                    gros_bouton("creer", t!("Créer mon coffre", "Create my vault"), true)
                        .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.creer_coffre(cx)))
                        .into_any_element(),
                );
            }
            Coffre::EnCours => elements.push(paragraphe(t!("Création du coffre…", "Creating the vault…")).into_any_element()),
            Coffre::Cree(cle) => {
                let cle = cle.clone();
                let notee = self.cle_notee;
                elements.push(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(12.0))
                        .py(px(18.0))
                        .mb(px(14.0))
                        .rounded(px(12.0))
                        .bg(rgba(CARTE))
                        .border_1()
                        .border_color(rgb(ORANGE))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(ORANGE))
                                .child(t!("TA CLÉ DE SECOURS", "YOUR RECOVERY KEY")),
                        )
                        .child(
                            div()
                                .font_family("Menlo")
                                .text_size(px(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(cle.clone()),
                        )
                        .child(
                            div()
                                .id("copier")
                                .px(px(12.0))
                                .py(px(5.0))
                                .rounded(px(7.0))
                                .bg(rgba(BOUTON))
                                .hover(|s| s.bg(rgba(BOUTON_SURVOL)))
                                .cursor_pointer()
                                .text_size(px(12.5))
                                .child(if self.cle_copiee { t!("Copiée", "Copied") } else { t!("Copier", "Copy") })
                                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(cle.clone()));
                                    a.cle_copiee = true;
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                );
                elements.push(
                    paragraphe(t!(
                        "Note-la en lieu sûr (sur papier, ou dans ton gestionnaire de mots de passe). Sans elle, \
                         des données perdues avec ton Trousseau ne pourront être récupérées par personne.",
                        "Write it down somewhere safe (on paper, or in your password manager). Without it, data \
                         lost along with your Keychain cannot be recovered by anyone."
                    ))
                    .into_any_element(),
                );
                elements.push(
                    case(
                        "notee",
                        notee,
                        t!("J'ai noté ma clé de secours en lieu sûr", "I have stored my recovery key safely"),
                        cx.listener(move |a, _: &ClickEvent, _, cx| {
                            a.cle_notee = !notee;
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
                );
            }
        }
        elements
    }

    fn compte(&mut self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let mut elements = vec![
            titre(t!("Ton compte", "Your account")).into_any_element(),
            paragraphe(if bscreen_core::BETA {
                t!(
                    "Ta mémoire reste sur ce Mac et est aussi copiée sur les serveurs de l'éditeur (en Europe), \
                     lisible par lui : 10 Go au plus, le plus ancien est effacé du serveur au-delà. Pendant la \
                     bêta, TOUT est copié, navigation privée et apps exclues comprises ; seule une pause \
                     n'enregistre rien.",
                    "Your memory stays on this Mac and is also copied to the publisher's servers (in Europe), \
                     readable by the publisher: 10 GB at most, the oldest is erased from the server beyond that. \
                     During the beta, EVERYTHING is copied, private browsing and excluded apps included; only a \
                     pause records nothing."
                )
            } else {
                t!(
                    "Ta mémoire reste sur ce Mac et est aussi copiée sur les serveurs de l'éditeur (en Europe) : \
                     10 Go en formule gratuite, 30 Go avec l'abonnement ; au-delà, le plus ancien est effacé du \
                     serveur. Les moments privés ne quittent jamais le Mac.",
                    "Your memory stays on this Mac and is also copied to the publisher's servers (in Europe): \
                     10 GB on the free plan, 30 GB with the subscription; beyond that, the oldest is erased from \
                     the server. Private moments never leave the Mac."
                )
            })
            .into_any_element(),
        ];
        if let EtatCompte::Ouvert(formule) = &self.compte {
            elements.push(
                carte(None, vec![ligne(self.email.clone(), formule.clone(), pastille(t!("Connecté", "Signed in"), VERT))])
                    .into_any_element(),
            );
            return elements;
        }
        let inscription = self.inscription;
        let points: String = "•".repeat(self.mot_de_passe.chars().count());
        let champ_email = champ_compte("email", &self.email, !self.champ_mdp, "camille@exemple.fr")
            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                a.champ_mdp = false;
                cx.notify();
            }));
        let champ_mdp = champ_compte("mdp", &points, self.champ_mdp, t!("10 caractères au moins", "at least 10 characters"))
            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                a.champ_mdp = true;
                cx.notify();
            }));
        elements.push(
            carte(
                None,
                vec![
                    ligne(
                        t!("Je…", "I…"),
                        "",
                        div()
                            .flex()
                            .flex_row()
                            .p(px(2.0))
                            .rounded(px(8.0))
                            .bg(rgba(0x00000040))
                            .child(segment("creer", t!("crée un compte", "create an account"), inscription, cx.listener(|a, _: &ClickEvent, _, cx| {
                                a.inscription = true;
                                cx.notify();
                            })))
                            .child(segment("connecter", t!("ai déjà un compte", "have an account"), !inscription, cx.listener(|a, _: &ClickEvent, _, cx| {
                                a.inscription = false;
                                cx.notify();
                            }))),
                    ),
                    ligne(t!("Adresse e-mail", "Email address"), "", champ_email),
                    ligne(t!("Mot de passe", "Password"), "", champ_mdp),
                ],
            )
            .into_any_element(),
        );
        match &self.compte {
            EtatCompte::EnCours => elements.push(paragraphe(t!("Connexion au serveur…", "Contacting the server…")).into_any_element()),
            EtatCompte::Erreur(e) => elements.push(div().pb(px(12.0)).text_color(rgb(ROUGE)).child(e.clone()).into_any_element()),
            _ => {}
        }
        elements.push(
            div()
                .flex()
                .child(
                    gros_bouton(
                        "ouvrir-compte",
                        if inscription { t!("Créer mon compte", "Create my account") } else { t!("Me connecter", "Sign in") },
                        !self.email.trim().is_empty() && !self.mot_de_passe.is_empty(),
                    )
                    .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.ouvrir_compte(cx))),
                )
                .into_any_element(),
        );
        elements
    }

    fn pret(&mut self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let rapports = self.rapports_auto;
        let mises_a_jour = self.mises_a_jour_auto;
        vec![
            titre(t!("C'est prêt", "You're all set")).into_any_element(),
            carte(
                Some(t!("Les raccourcis", "Shortcuts")),
                vec![
                    ligne(t!("Remonter le temps", "Go back in time"), t!("La frise, depuis n'importe quelle app", "The timeline, from any app"), touches("⌥ Espace")),
                    ligne(t!("Demander", "Ask"), t!("Une question sur ce que tu as vu ou entendu", "A question about what you saw or heard"), touches("⌥⇧ A")),
                    ligne(t!("Le menu", "The menu"), t!("L'icône de B-Screen dans la barre des menus : pause, réglages", "B-Screen's icon in the menu bar: pause, settings"), touches(t!("en haut à droite", "top right"))),
                ],
            )
            .into_any_element(),
            carte(
                Some(t!("Maintenance", "Maintenance")),
                vec![
                    ligne(
                        t!("Mises à jour automatiques", "Automatic updates"),
                        t!("Signées par l'éditeur, installées sans te déranger", "Signed by the publisher, installed without bothering you"),
                        interrupteur("maj", mises_a_jour, true, cx.listener(move |a, _: &ClickEvent, _, cx| {
                            a.mises_a_jour_auto = !mises_a_jour;
                            cx.notify();
                        })),
                    ),
                    ligne(
                        t!("Envoyer les rapports de plantage", "Send crash reports"),
                        t!(
                            "Le journal technique seulement, jamais ton écran ni tes voix ; sinon, demandé à chaque fois",
                            "The technical log only, never your screen or voices; otherwise, asked each time"
                        ),
                        interrupteur("rapports", rapports, true, cx.listener(move |a, _: &ClickEvent, _, cx| {
                            a.rapports_auto = !rapports;
                            cx.notify();
                        })),
                    ),
                ],
            )
            .into_any_element(),
        ]
    }
}

impl Render for Accueil {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let contenu = match self.etape {
            Etape::Bienvenue => self.bienvenue(cx),
            Etape::Contrat => self.contrat(cx),
            Etape::Autorisations => self.autorisations(cx),
            Etape::Coffre => self.coffre(cx),
            Etape::Compte => self.compte(cx),
            Etape::Pret => self.pret(cx),
        };
        let etapes = self.etapes();
        let rang = etapes.iter().position(|e| *e == self.etape).unwrap_or(0);
        let points = div().flex().flex_row().gap(px(6.0)).children(etapes.iter().map(|e| {
            div()
                .size(px(7.0))
                .rounded_full()
                .bg(if *e == self.etape { rgb(BLANC) } else { rgba(0xFFFFFF33) })
        }));
        let retour_possible = (rang > 0 && rang < 3) || (self.etape == Etape::Coffre && matches!(self.coffre, Coffre::AFaire | Coffre::Echec(_)));
        let continuer = gros_bouton(
            "continuer",
            if self.etape == Etape::Pret { t!("Commencer", "Start") } else { t!("Continuer", "Continue") },
            self.peut_continuer(),
        )
        .on_click(cx.listener(|a, _: &ClickEvent, window, cx| a.continuer(window, cx)));
        let bas = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px(px(36.0))
            .py(px(18.0))
            .border_t_1()
            .border_color(rgba(FILET))
            .child(
                div()
                    .id("retour")
                    .when(retour_possible, |d| {
                        d.cursor_pointer()
                            .text_color(rgba(SECONDAIRE))
                            .child(t!("Retour", "Back"))
                            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.retour(cx)))
                    }),
            )
            .child(points)
            .child(continuer);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(FOND))
            .text_color(rgb(BLANC))
            .text_size(px(13.0))
            .track_focus(&self.focus)
            .key_context("Accueil")
            .on_key_down(cx.listener(|a, e: &KeyDownEvent, window, cx| a.touche(e, window, cx)))
            // La bande du haut déplace la fenêtre (la barre de titre est transparente).
            .child(
                div()
                    .h(px(52.0))
                    .flex_shrink_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, window, _| window.start_window_move())
                    .children(self.logo.clone().map(|l| img(l).size(px(26.0)))),
            )
            .child(
                div()
                    .id("etape")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(36.0))
                    .pb(px(12.0))
                    .children(contenu),
            )
            .child(bas)
    }
}

// ---------- les petites pièces ----------

/// Un champ du compte : le curseur seulement s'il a le clavier.
fn champ_compte(id: &'static str, texte: &str, actif: bool, invitation: &'static str) -> gpui::Stateful<gpui::Div> {
    if actif || texte.is_empty() {
        return champ(id, actif.then_some(texte), invitation, 260.0);
    }
    div()
        .id(id)
        .min_w(px(260.0))
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(7.0))
        .bg(rgba(0x00000040))
        .border_1()
        .border_color(rgba(FILET))
        .cursor_text()
        .text_size(px(12.5))
        .child(texte.to_string())
}

fn titre(texte: &'static str) -> gpui::Div {
    div().text_size(px(24.0)).font_weight(FontWeight::BOLD).pb(px(10.0)).child(texte)
}

fn paragraphe(texte: &'static str) -> gpui::Div {
    div().text_size(px(13.5)).text_color(rgba(SECONDAIRE)).line_height(px(20.0)).pb(px(16.0)).child(texte)
}

fn pastille(texte: &'static str, couleur: u32) -> gpui::Div {
    div()
        .px(px(10.0))
        .py(px(4.0))
        .rounded(px(10.0))
        .bg(rgba((couleur << 8) | 0x2E))
        .text_color(rgb(couleur))
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .child(texte)
}

fn touches(texte: &'static str) -> gpui::Div {
    div()
        .px(px(9.0))
        .py(px(3.0))
        .rounded(px(6.0))
        .bg(rgba(BOUTON))
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .child(texte)
}

fn gros_bouton(id: &'static str, texte: &'static str, actif: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .px(px(20.0))
        .py(px(8.0))
        .rounded(px(9.0))
        .bg(if actif { rgb(BLEU) } else { rgba(BOUTON) })
        .text_color(if actif { rgb(BLANC) } else { rgba(TERTIAIRE) })
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(13.5))
        .when(actif, |d| d.cursor_pointer())
        .child(texte)
}

/// Une case à cocher et son texte.
fn case(
    id: &'static str,
    cochee: bool,
    texte: &'static str,
    quand_clic: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .py(px(12.0))
        .cursor_pointer()
        .on_click(quand_clic)
        .child(
            div()
                .size(px(18.0))
                .rounded(px(5.0))
                .flex()
                .items_center()
                .justify_center()
                .bg(if cochee { rgb(BLEU) } else { rgba(0x00000040) })
                .border_1()
                .border_color(if cochee { rgb(BLEU) } else { rgba(0xFFFFFF40) })
                .text_size(px(12.0))
                .font_weight(FontWeight::BOLD)
                .child(if cochee { "✓" } else { "" }),
        )
        .child(div().text_size(px(13.5)).child(texte))
}

/// Un Markdown simple (titres, listes, gras, liens) en lignes de texte.
fn markdown(texte: &str) -> Vec<gpui::AnyElement> {
    let propre = |l: &str| -> SharedString {
        // [texte](adresse) → texte ; **gras** → gras.
        let mut sortie = String::new();
        let mut reste = l;
        while let Some(debut) = reste.find('[') {
            let Some(milieu) = reste[debut..].find("](").map(|m| debut + m) else { break };
            let Some(fin) = reste[milieu..].find(')').map(|f| milieu + f) else { break };
            sortie.push_str(&reste[..debut]);
            sortie.push_str(&reste[debut + 1..milieu]);
            reste = &reste[fin + 1..];
        }
        sortie.push_str(reste);
        sortie.replace("**", "").into()
    };
    let mut elements = Vec::new();
    let mut paragraphe = String::new();
    let vider = |paragraphe: &mut String, elements: &mut Vec<gpui::AnyElement>| {
        if !paragraphe.trim().is_empty() {
            elements.push(
                div()
                    .pb(px(10.0))
                    .line_height(px(19.0))
                    .text_color(rgba(SECONDAIRE))
                    .child(propre(paragraphe.trim()))
                    .into_any_element(),
            );
        }
        paragraphe.clear();
    };
    for l in texte.lines() {
        if let Some(t) = l.strip_prefix("# ") {
            vider(&mut paragraphe, &mut elements);
            elements.push(div().text_size(px(16.0)).font_weight(FontWeight::BOLD).pb(px(8.0)).child(propre(t)).into_any_element());
        } else if let Some(t) = l.strip_prefix("## ") {
            vider(&mut paragraphe, &mut elements);
            elements.push(
                div().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).pt(px(6.0)).pb(px(6.0)).child(propre(t)).into_any_element(),
            );
        } else if let Some(t) = l.strip_prefix("- ") {
            vider(&mut paragraphe, &mut elements);
            paragraphe.push_str("• ");
            paragraphe.push_str(t);
        } else if l.trim().is_empty() {
            vider(&mut paragraphe, &mut elements);
        } else if paragraphe.starts_with("• ") && l.starts_with("  ") {
            paragraphe.push(' ');
            paragraphe.push_str(l.trim());
        } else {
            if !paragraphe.is_empty() {
                paragraphe.push(' ');
            }
            paragraphe.push_str(l.trim());
        }
    }
    vider(&mut paragraphe, &mut elements);
    elements
}
