//! UI texts in Spanish and English.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lang {
    Es,
    En,
}

impl Lang {
    pub fn from_pref(pref: &str) -> Lang {
        match pref {
            "es" => Lang::Es,
            "en" => Lang::En,
            _ if crate::platform::system_is_spanish() => Lang::Es,
            _ => Lang::En,
        }
    }
}

/// Built-in explanation of the known options ("?" button). An option in the JSON with its own `help` replaces it.
/// Format: paragraphs and lines "• value: explanation".
pub fn option_help(lang: Lang, key: &str) -> &'static str {
    let es = lang == Lang::Es;
    match (key, es) {
        ("context", true) => "Máximo de tokens que caben en una conversación: lo que envías (mensajes, código, documentos) más la respuesta.\n\
            La memoria de la conversación (caché KV) crece con el contexto y sale de la misma VRAM que usan los expertos del modelo: un contexto más grande permite textos más largos, pero puede dejar menos expertos en la GPU y bajar la velocidad.\n\
            \n\
            • 32K: chat normal y preguntas cortas; deja la mayor parte de la VRAM al modelo.\n\
            • 64K: código y documentos medianos.\n\
            • 128K: proyectos grandes, agentes de código, PDFs largos.\n\
            • 256K o más: solo si de verdad lo necesitas y tu GPU va sobrada.\n\
            \n\
            Elige el menor que cubra tu uso habitual.",
        ("context", false) => "Most tokens a conversation can hold: what you send (messages, code, documents) plus the reply.\n\
            The conversation memory (KV cache) grows with the context and comes from the same VRAM the model's experts use: a bigger context allows longer texts but can leave fewer experts on the GPU and lower the speed.\n\
            \n\
            • 32K: normal chat and short questions; leaves most VRAM to the model.\n\
            • 64K: code and medium documents.\n\
            • 128K: big projects, coding agents, long PDFs.\n\
            • 256K or more: only if you really need it and your GPU has room to spare.\n\
            \n\
            Pick the smallest that covers your usual work.",
        ("kv", true) => "Formato en que se guarda la memoria de la conversación (caché KV). Menos bits = menos memoria, y esa memoria queda para el modelo o para más contexto.\n\
            \n\
            • int8: el que recomienda Basalt; buen equilibrio entre precisión y memoria.\n\
            • nvfp4: unos 40 % menos de memoria que int8, con una pérdida de precisión pequeña. Útil en GPUs con poca VRAM o con contextos largos.\n\
            • k8v4: claves en 8 bits y valores en 4; no está medido en todos los modelos.\n\
            • fp16: máxima precisión, el doble de memoria que int8.",
        ("kv", false) => "How the conversation memory (KV cache) is stored. Fewer bits = less memory, left for the model or for more context.\n\
            \n\
            • int8: Basalt's recommendation; a good balance of precision and memory.\n\
            • nvfp4: about 40 % less memory than int8 with a small precision loss. Useful on GPUs with little VRAM or with long contexts.\n\
            • k8v4: 8-bit keys and 4-bit values; not measured on every model.\n\
            • fp16: full precision, twice the memory of int8.",
        ("drafter", true) => "Decodificación especulativa: un modelo pequeño propone varios tokens y el modelo grande los comprueba de una vez. La respuesta es la misma; solo cambia la velocidad.\n\
            \n\
            • DFlash 2: el de serie; propone bloques largos y suele ser el más rápido si sobra VRAM.\n\
            • MTP: más ligero (aprox. medio GiB menos de VRAM). En GPUs justas de memoria deja más expertos en la GPU y puede salir más rápido.\n\
            • Sin drafter: sin especulación; solo para comparar o depurar.\n\
            \n\
            Si dudas, prueba los dos y quédate con el que dé más tok/s.",
        ("drafter", false) => "Speculative decoding: a small model proposes several tokens and the big model checks them at once. The answer is the same; only the speed changes.\n\
            \n\
            • DFlash 2: the default; drafts long blocks and is usually fastest when VRAM is plentiful.\n\
            • MTP: lighter (about half a GiB less VRAM). On GPUs short of memory it leaves more experts on the GPU and can end up faster.\n\
            • No drafter: no speculation; only to compare or debug.\n\
            \n\
            If unsure, try both and keep the one with more tok/s.",
        ("port", true) => "Puerto TCP local en el que escucha Basalt (http://127.0.0.1:PUERTO).\n\
            Cámbialo solo si otro programa ya usa ese puerto. Los clientes (Claude Code, Open WebUI, scripts…) tienen que apuntar al mismo puerto.",
        ("port", false) => "Local TCP port Basalt listens on (http://127.0.0.1:PORT).\n\
            Change it only if another program already uses that port. Clients (Claude Code, Open WebUI, scripts…) must point to the same port.",
        ("vision", true) => "Entrada de imágenes (y de PDFs escaneados) para los modelos que la admiten.\n\
            \n\
            • dynamic: el lector de imágenes toma VRAM solo mientras lee una imagen; sin coste el resto del tiempo. La opción normal.\n\
            • off: sin imágenes; no gasta nada.\n\
            • cpu: sin VRAM, pero mucho más lento.",
        ("vision", false) => "Image input (and scanned PDFs) for models that support it.\n\
            \n\
            • dynamic: the image reader borrows VRAM only while it reads an image; no cost the rest of the time. The usual choice.\n\
            • off: no images; costs nothing.\n\
            • cpu: no VRAM, but much slower.",
        _ => "",
    }
}

/// Standard (Spanish, English) label of a known launch option. Used to translate labels stored in the JSON.
pub fn standard_label(key: &str) -> Option<(&'static str, &'static str)> {
    Some(match key {
        "context" => ("Contexto", "Context"),
        "kv" => ("Caché KV", "KV cache"),
        "drafter" => ("Drafter", "Drafter"),
        "port" => ("Puerto", "Port"),
        "vision" => ("Visión", "Vision"),
        _ => return None,
    })
}

/// Standard (Spanish, English) label of a choice value that has words in it.
pub fn standard_choice_label(value: &str) -> Option<(&'static str, &'static str)> {
    match value {
        "off" => Some(("Sin drafter", "No drafter")),
        _ => None,
    }
}

/// Standard (Spanish, English) label of a status field, by its path.
pub fn standard_field_label(path: &str) -> Option<(&'static str, &'static str)> {
    Some(match path {
        "model" => ("Modelo", "Model"),
        "context.max_positions" => ("Contexto", "Context"),
        "uptime_s" => ("Activo", "Uptime"),
        "activity.requests" => ("Peticiones", "Requests"),
        "machine.gpu.power_w" => ("Potencia", "Power"),
        _ => return None,
    })
}

pub fn t(lang: Lang, key: &str) -> &'static str {
    let es = lang == Lang::Es;
    macro_rules! s {
        ($e:expr, $n:expr) => {
            if es {
                $e
            } else {
                $n
            }
        };
    }
    match key {
        // status
        "stopped" => s!("Parado", "Stopped"),
        "starting" => s!("Cargando", "Loading"),
        "running" => s!("En marcha", "Running"),
        "idle" => s!("Servidor arriba, modelo descargado", "Server up, model unloaded"),
        "stopping" => s!("Parando…", "Stopping…"),
        "error" => s!("Error", "Error"),
        // buttons
        "start" => s!("Iniciar Basalt", "Start Basalt"),
        "stop" => s!("Parar Basalt", "Stop Basalt"),
        "loading_btn" => s!("Cargando…", "Loading…"),
        "stopping_btn" => s!("Parando…", "Stopping…"),
        "open_web" => s!("Abrir consola web", "Open web console"),
        "view_log" => s!("Ver log", "View log"),
        "copy" => s!("Copiar", "Copy"),
        "copied" => s!("Copiado", "Copied"),
        "use" => s!("Usar", "Use"),
        "save" => s!("Guardar", "Save"),
        "cancel" => s!("Cancelar", "Cancel"),
        "choose" => s!("Elegir…", "Browse…"),
        "ok" => s!("Entendido", "Got it"),
        // sections
        "settings" => s!("Ajustes de arranque", "Launch settings"),
        "next_start" => s!("Se aplican al próximo inicio", "Applied on next start"),
        "unsupported" => s!("no soportado por esta versión de Basalt", "not supported by this Basalt version"),
        "address" => s!("Dirección", "Address"),
        "api" => s!("API", "API"),
        // menu
        "menu_visible" => s!("Ajustes visibles", "Visible settings"),
        "menu_show_status" => s!("Mostrar datos del servidor", "Show server data"),
        "menu_basalt" => s!("Basalt…", "Basalt…"),
        "menu_logs" => s!("Abrir carpeta de logs", "Open logs folder"),
        "menu_config" => s!("Abrir el fichero de configuración", "Open the settings file"),
        "menu_about" => s!("Acerca de", "About"),
        "show_all" => s!("Mostrar todos", "Show all"),
        "hide_all" => s!("Ocultar todos", "Hide all"),
        // installation
        "basalt_title" => s!("Instalación de Basalt", "Basalt installation"),
        "basalt_dir" => s!("Carpeta de Basalt", "Basalt folder"),
        "model" => s!("Modelo (.basalt)", "Model (.basalt)"),
        "dll_dirs" => s!("Carpetas añadidas al PATH (una por línea)", "Folders added to PATH (one per line)"),
        "log_dir" => s!("Carpeta de logs (vacío = <Basalt>/logs)", "Logs folder (empty = <Basalt>/logs)"),
        "detected" => s!("Detectado", "Detected"),
        "checking" => s!("Comprobando…", "Checking…"),
        "all_ok" => s!("Todo en orden", "All good"),
        "not_found" => s!("no encontrado", "not found"),
        "tested_with" => s!("Probado con", "Tested with"),
        "newer_found" => s!("Hay otra versión de Basalt", "Another Basalt version found"),
        // tray
        "tray_open" => s!("Abrir Basalt", "Open Basalt"),
        "tray_copy_api" => s!("Copiar URL de la API", "Copy API URL"),
        "tray_quit_stop" => s!("Cerrar y apagar Basalt", "Quit and stop Basalt"),
        "tray_quit" => s!("Cerrar", "Quit"),
        "tray_notice" => s!(
            "Basalt sigue en marcha. La app queda en la bandeja del sistema (el panal junto al reloj): clic para volver, clic derecho para pararlo y cerrar.",
            "Basalt keeps running. The app stays in the system tray (the honeycomb by the clock): click to come back, right-click to stop it and quit."
        ),
        // pre-start check and messages
        "pf_no_dir" => s!("No hay carpeta de Basalt configurada (menú ⋯ → Basalt…)", "No Basalt folder set (menu ⋯ → Basalt…)"),
        "pf_dir_missing" => s!("No existe la carpeta de Basalt", "Basalt folder not found"),
        "pf_no_exe" => s!("No encuentro bin/basalt dentro de la carpeta de Basalt", "bin/basalt not found in the Basalt folder"),
        "pf_exe_fails" => s!("El ejecutable de Basalt no responde a --version (¿faltan DLL de CUDA en el PATH?)", "Basalt does not answer --version (CUDA DLLs missing from PATH?)"),
        "pf_no_model" => s!("No hay modelo configurado", "No model set"),
        "pf_model_missing" => s!("No existe el modelo", "Model file not found"),
        "port_busy" => s!("El puerto ya está en uso", "The port is already in use"),
        "port_foreign" => s!("El puerto lo usa otro programa que no es Basalt; no toco nada", "Another program (not Basalt) uses the port; leaving it alone"),
        "skipped" => s!("Omitido (esta versión de Basalt no lo admite)", "Skipped (not supported by this Basalt version)"),
        "unknown_extra" => s!("Flags extra que esta versión no anuncia", "Extra flags this version does not list"),
        "busy_wait" => s!("Basalt está ocupado (generando o cargando); espero…", "Basalt is busy (generating or loading); waiting…"),
        "unloading" => s!("Descargando el modelo…", "Unloading the model…"),
        "closing" => s!("Cerrando los procesos de Basalt…", "Closing Basalt's processes…"),
        "stopped_ok" => s!("Basalt parado. VRAM y RAM liberadas.", "Basalt stopped. VRAM and RAM released."),
        "no_unload" => s!("No se pudo descargar limpio: el perfil de expertos puede no haberse guardado", "Could not unload cleanly: the expert profile may not have been saved"),
        "still_listening" => s!("Algo sigue escuchando en el puerto", "Something still listens on the port"),
        "exited" => s!("Basalt terminó durante la carga", "Basalt exited while loading"),
        "not_running" => s!("Basalt no está en marcha", "Basalt is not running"),
        "ready" => s!("Listo", "Ready"),
        "version_differs" => s!("Versión distinta de la probada", "Version differs from the tested one"),
        // Auto / Test
        "testing" => s!("Ejecutando test", "Running test"),
        "test_running" => s!("Ejecutando test…", "Running test…"),
        "test_stop" => s!("Pulsa para detener", "Click to stop"),
        "test_measuring" => s!("midiendo", "measuring"),
        "test_nothing" => s!("No hay nada que probar (revisa \"autotest.vary\" en el JSON)", "Nothing to test (check \"autotest.vary\" in the JSON)"),
        "test_cancelled" => s!("Test cancelado", "Test cancelled"),
        "test_all_failed" => s!("Ninguna combinación funcionó", "No combination worked"),
        "test_done" => s!("Test terminado. Mejor combinación", "Test finished. Best combination"),
        "test_apply" => s!("Pulsa Auto para aplicarla.", "Press Auto to apply it."),
        "test_hint" => s!(
            "Arranca Basalt con varias combinaciones de drafter y caché KV, mide la velocidad de cada una y guarda la mejor como recomendación de Auto (la primera se repite al final, porque se mide con la caché del sistema aún fría). Tarda unos 4–5 min. Basalt tiene que estar parado.",
            "Starts Basalt with several drafter and KV cache combinations, measures each one's speed and saves the best as Auto's recommendation (the first is repeated at the end, since it runs with a cold system cache). Takes about 4–5 min. Basalt must be stopped."
        ),
        "test_needs_stop" => s!("Para Basalt antes de lanzar el test", "Stop Basalt before running the test"),
        "auto_hint_hw" => s!("Recomendación estimada por hardware", "Recommendation estimated from hardware"),
        "auto_hint_test" => s!("Recomendación medida por el test", "Recommendation measured by the test"),
        "auto_hint_none" => s!("Aún no hay recomendación", "No recommendation yet"),
        "menu_limit" => s!("Límite de", "Limit of"),
        // settings view
        "settings_open" => s!("Ajustes", "Settings"),
        "settings_back" => s!("Volver", "Back"),
        "tab_advanced" => s!("Avanzado", "Advanced"),
        "tab_install" => s!("Instalación", "Installation"),
        "tab_about" => s!("Acerca de", "About"),
        "limit_note" => s!(
            "Máximo que ofrece el deslizador. El techo real depende del modelo cargado y de la memoria disponible.",
            "Highest value the slider offers. The real ceiling depends on the loaded model and the available memory."
        ),
        "sec_data" => s!("Datos del servidor", "Server data"),
        "sec_language" => s!("Idioma", "Language"),
        "lang_auto" => s!("Automático (sistema)", "Automatic (system)"),
        "sec_close" => s!("Al cerrar la ventana con Basalt en marcha", "When closing the window while Basalt runs"),
        "close_tray" => s!("Minimizar a la bandeja", "Minimize to the tray"),
        "close_tray_desc" => s!(
            "La app sigue junto al reloj; clic en el panal para volver. Basalt sigue en marcha.",
            "The app stays by the clock; click the honeycomb to come back. Basalt keeps running."
        ),
        "close_stop" => s!("Salir y detener Basalt", "Quit and stop Basalt"),
        "close_stop_desc" => s!(
            "Descarga el modelo (guarda el perfil de expertos), para Basalt y cierra la app.",
            "Unloads the model (saving the expert profile), stops Basalt and quits the app."
        ),
        "close_leave" => s!("Salir sin detener Basalt", "Quit without stopping Basalt"),
        "close_leave_desc" => s!(
            "Cierra la app y deja Basalt sirviendo, para liberar la memoria de la app. Para pararlo luego: abrir la app o parar-basalt.bat.",
            "Quits the app and leaves Basalt serving, to free the app's memory. To stop it later: open the app or run Basalt.exe stop."
        ),
        "sec_files" => s!("Ficheros", "Files"),
        "install_locked" => s!("Para Basalt para cambiar la instalación.", "Stop Basalt to change the installation."),
        "about_app" => s!(
            "© 2026 Alejandro Gil Segura, licencia MIT.",
            "© 2026 Alejandro Gil Segura, MIT license."
        ),
        "about_basalt" => s!(
            "Esta app es una herramienta no oficial para gestionar el servidor Basalt y no está afiliada al proyecto.\nBasalt, su nombre e icono: © 2026 Jesús Gulfo, licencia MIT.",
            "This app is an unofficial tool to manage the Basalt server, not affiliated with the project.\nBasalt, its name and icon: © 2026 Jesús Gulfo, MIT license."
        ),
        // updates of the app
        "sec_updates" => s!("Actualizaciones", "Updates"),
        "upd_check" => s!("Buscar actualizaciones", "Check for updates"),
        "upd_at_start" => s!("Buscar actualizaciones al iniciar", "Check for updates at startup"),
        "upd_latest" => s!("Tienes la última versión.", "You have the latest version."),
        "upd_check_failed" => s!("No se pudo comprobar", "Could not check"),
        "upd_available" => s!("Nueva versión:", "New version:"),
        "upd_click_download" => s!("Pulsa para descargarla", "Click to download it"),
        "upd_downloading" => s!("Descargando", "Downloading"),
        "upd_failed" => s!("No se pudo actualizar", "Could not update"),
        "upd_ready" => s!("Descargada la versión", "Downloaded version"),
        "upd_restart_short" => s!("Actualizar", "Update"),
        "upd_restart" => s!("Actualizar y reiniciar", "Update and restart"),
        "upd_restart_hint" => s!(
            "Pulsa para reiniciar la app con ella; si Basalt está en marcha, sigue en marcha",
            "Click to restart the app with it; Basalt keeps running if it is running"
        ),
        "upd_wait" => s!(
            "Se puede instalar cuando Basalt termine de arrancar, de parar o el test",
            "It can be installed once Basalt finishes starting, stopping or testing"
        ),
        "upd_download" => s!("Descargar", "Download"),
        "upd_notes" => s!("Ver novedades", "Release notes"),
        _ => "?",
    }
}
