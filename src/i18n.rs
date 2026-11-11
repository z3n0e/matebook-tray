// SPDX-License-Identifier: GPL-3.0-or-later
//! Minimal built-in translations. The language is picked from the POSIX
//! locale variables in their standard precedence: LC_ALL, LC_MESSAGES, LANG.

use crate::hw::Mode;

pub struct Strings {
    pub app_name: &'static str,
    pub protection: &'static str, // "Battery protection"
    pub off: &'static str,
    pub home: &'static str,
    pub office: &'static str,
    pub travel: &'static str,
    pub custom: &'static str,
    pub unavailable: &'static str,
    pub custom_menu: &'static str,
    pub start_menu: &'static str,
    pub end_menu: &'static str,
    pub fn_lock: &'static str,
    pub lock_on: &'static str,
    pub lock_off: &'static str,
    pub kbd_menu: &'static str,
    pub always_on: &'static str,
    pub autostart: &'static str,
    pub applying: &'static str,
    pub read_only: &'static str,
    pub not_persistent: &'static str,
    pub quit: &'static str,
    pub error_title: &'static str,
}

impl Strings {
    pub fn mode(&self, m: Mode) -> &'static str {
        match m {
            Mode::Off => self.off,
            Mode::Home => self.home,
            Mode::Office => self.office,
            Mode::Travel => self.travel,
            Mode::Custom => self.custom,
        }
    }
}

static EN: Strings = Strings {
    app_name: "MateBook battery and Fn-Lock",
    protection: "Battery protection",
    off: "Off",
    home: "Home",
    office: "Office",
    travel: "Travel",
    custom: "Custom",
    unavailable: "unavailable",
    custom_menu: "Custom thresholds",
    start_menu: "Start charging below",
    end_menu: "Stop charging at",
    fn_lock: "Fn-Lock (F1–F12 without Fn)",
    lock_on: "On",
    lock_off: "Off",
    kbd_menu: "Keyboard backlight timeout",
    always_on: "Always on",
    autostart: "Start at login",
    applying: "Applying…",
    read_only: "Read-only: add your user to the huawei-wmi group",
    not_persistent: "Install huawei-wmi to keep settings after reboot",
    quit: "Quit",
    error_title: "MateBook: setting not applied",
};

static IT: Strings = Strings {
    app_name: "MateBook batteria e Fn-Lock",
    protection: "Protezione batteria",
    off: "Disattivata",
    home: "Casa",
    office: "Ufficio",
    travel: "Viaggio",
    custom: "Personalizzata",
    unavailable: "non disponibile",
    custom_menu: "Soglie personalizzate",
    start_menu: "Inizia a caricare sotto",
    end_menu: "Smetti di caricare al",
    fn_lock: "Fn-Lock (F1–F12 senza Fn)",
    lock_on: "attivo",
    lock_off: "disattivo",
    kbd_menu: "Spegnimento retroilluminazione tastiera",
    always_on: "Sempre accesa",
    autostart: "Avvia all'accesso",
    applying: "Applicazione in corso…",
    read_only: "Sola lettura: aggiungi l'utente al gruppo huawei-wmi",
    not_persistent: "Installa huawei-wmi per mantenere le impostazioni al riavvio",
    quit: "Esci",
    error_title: "MateBook: impostazione non applicata",
};

static DE: Strings = Strings {
    app_name: "MateBook Akku und Fn-Lock",
    protection: "Akkuschutz",
    off: "Aus",
    home: "Zuhause",
    office: "Büro",
    travel: "Reise",
    custom: "Benutzerdefiniert",
    unavailable: "nicht verfügbar",
    custom_menu: "Benutzerdefinierte Schwellen",
    start_menu: "Laden beginnen unter",
    end_menu: "Laden beenden bei",
    fn_lock: "Fn-Lock (F1–F12 ohne Fn)",
    lock_on: "an",
    lock_off: "aus",
    kbd_menu: "Tastaturbeleuchtung ausschalten nach",
    always_on: "Immer an",
    autostart: "Beim Anmelden starten",
    applying: "Wird angewendet…",
    read_only: "Nur lesen: Benutzer zur Gruppe huawei-wmi hinzufügen",
    not_persistent: "huawei-wmi installieren, um Einstellungen nach Neustart zu behalten",
    quit: "Beenden",
    error_title: "MateBook: Einstellung nicht übernommen",
};

static ES: Strings = Strings {
    app_name: "MateBook batería y Fn-Lock",
    protection: "Protección de batería",
    off: "Desactivada",
    home: "Casa",
    office: "Oficina",
    travel: "Viaje",
    custom: "Personalizada",
    unavailable: "no disponible",
    custom_menu: "Umbrales personalizados",
    start_menu: "Empezar a cargar por debajo de",
    end_menu: "Dejar de cargar al",
    fn_lock: "Fn-Lock (F1–F12 sin Fn)",
    lock_on: "activado",
    lock_off: "desactivado",
    kbd_menu: "Apagado de la luz del teclado",
    always_on: "Siempre encendida",
    autostart: "Iniciar al iniciar sesión",
    applying: "Aplicando…",
    read_only: "Solo lectura: añade tu usuario al grupo huawei-wmi",
    not_persistent: "Instala huawei-wmi para conservar los ajustes al reiniciar",
    quit: "Salir",
    error_title: "MateBook: ajuste no aplicado",
};

static RU: Strings = Strings {
    app_name: "MateBook: батарея и Fn-Lock",
    protection: "Защита батареи",
    off: "Выкл.",
    home: "Дом",
    office: "Офис",
    travel: "Поездка",
    custom: "Своя",
    unavailable: "недоступно",
    custom_menu: "Свои пороги",
    start_menu: "Начинать зарядку ниже",
    end_menu: "Прекращать зарядку на",
    fn_lock: "Fn-Lock (F1–F12 без Fn)",
    lock_on: "вкл.",
    lock_off: "выкл.",
    kbd_menu: "Тайм-аут подсветки клавиатуры",
    always_on: "Всегда вкл.",
    autostart: "Запускать при входе",
    applying: "Применение…",
    read_only: "Только чтение: добавьте пользователя в группу huawei-wmi",
    not_persistent: "Установите huawei-wmi, чтобы сохранять настройки после перезагрузки",
    quit: "Выход",
    error_title: "MateBook: настройка не применена",
};

pub fn detect() -> &'static Strings {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .find(|v| !v.is_empty())
        .unwrap_or_default();
    for_locale(&locale)
}

fn for_locale(locale: &str) -> &'static Strings {
    let lang = locale.split(['_', '.', '@', '-']).next().unwrap_or("");
    match lang {
        "it" => &IT,
        "de" => &DE,
        "es" => &ES,
        "ru" => &RU,
        _ => &EN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_parsing() {
        assert_eq!(for_locale("it_IT.UTF-8").quit, "Esci");
        assert_eq!(for_locale("de_DE@euro").quit, "Beenden");
        assert_eq!(for_locale("C").quit, "Quit");
        assert_eq!(for_locale("").quit, "Quit");
        assert_eq!(for_locale("pt_BR.UTF-8").quit, "Quit");
    }
}
