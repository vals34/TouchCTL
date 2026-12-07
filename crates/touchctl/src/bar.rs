//! Vertical tool strip, same order as QtScrcpy's ToolForm
//! (group, notification, settings, rotate, screen, power, volume, apps, menu, home, back,
//! screenshot, clipboard). Camera buttons are not.

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Group,
    Notify,
    Settings,
    Collapse,
    Rotate,
    ScreenOn,
    ScreenOff,
    Power,
    VolUp,
    VolDown,
    Apps,
    Menu,
    Home,
    Back,
    Shot,
    Record,
    Clip,
}

pub struct ToolButton {
    pub tool: Tool,
    pub label: &'static str,
    pub tip_fr: &'static str,
    pub tip_en: &'static str,
}

pub const TOOLS: &[ToolButton] = &[
    ToolButton {
        tool: Tool::Group,
        label: "Grp",
        tip_fr: "Contrôle de groupe",
        tip_en: "Group control",
    },
    ToolButton {
        tool: Tool::Notify,
        label: "Ntf",
        tip_fr: "Notifications",
        tip_en: "Notifications",
    },
    ToolButton {
        tool: Tool::Settings,
        label: "Régl",
        tip_fr: "Panneau des réglages",
        tip_en: "Settings panel",
    },
    ToolButton {
        tool: Tool::Collapse,
        label: "Ferm",
        tip_fr: "Fermer les panneaux",
        tip_en: "Collapse panels",
    },
    ToolButton {
        tool: Tool::Rotate,
        label: "Rot",
        tip_fr: "Pivoter",
        tip_en: "Rotate",
    },
    ToolButton {
        tool: Tool::ScreenOn,
        label: "Écr+",
        tip_fr: "Allumer l’écran",
        tip_en: "Screen on",
    },
    ToolButton {
        tool: Tool::ScreenOff,
        label: "Écr-",
        tip_fr: "Éteindre l’écran",
        tip_en: "Screen off",
    },
    ToolButton {
        tool: Tool::Power,
        label: "Alim",
        tip_fr: "Alimentation",
        tip_en: "Power",
    },
    ToolButton {
        tool: Tool::VolUp,
        label: "V+",
        tip_fr: "Volume +",
        tip_en: "Volume up",
    },
    ToolButton {
        tool: Tool::VolDown,
        label: "V-",
        tip_fr: "Volume −",
        tip_en: "Volume down",
    },
    ToolButton {
        tool: Tool::Apps,
        label: "Apps",
        tip_fr: "Applications récentes",
        tip_en: "App switch",
    },
    ToolButton {
        tool: Tool::Menu,
        label: "Menu",
        tip_fr: "Menu",
        tip_en: "Menu",
    },
    ToolButton {
        tool: Tool::Home,
        label: "Acc",
        tip_fr: "Accueil",
        tip_en: "Home",
    },
    ToolButton {
        tool: Tool::Back,
        label: "Ret",
        tip_fr: "Retour",
        tip_en: "Back",
    },
    ToolButton {
        tool: Tool::Shot,
        label: "Cap",
        tip_fr: "Capture",
        tip_en: "Screenshot",
    },
    ToolButton {
        tool: Tool::Record,
        label: "Rec",
        tip_fr: "Enregistrement H.264",
        tip_en: "H.264 recording",
    },
    ToolButton {
        tool: Tool::Clip,
        label: "Pres",
        tip_fr: "Copier le presse-papiers",
        tip_en: "Copy clipboard",
    },
];
