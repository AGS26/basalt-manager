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

/// Use the same labels in the menu and its help, including custom labels from the settings file.
pub fn choice_label(lang: Lang, key: &str, c: &crate::config::Choice) -> String {
    let shown = if c.label.is_empty() { &c.value } else { &c.label };
    if let Some((es, en)) = standard_choice_label(key, &c.value) {
        if (shown == &c.value && c.value != "off") || shown == es || shown == en {
            return if lang == Lang::Es { es } else { en }.into();
        }
    }
    shown.clone()
}

fn choice_help(lang: Lang, key: &str, value: &str, family: Option<&crate::family::Family>) -> &'static str {
    let (es, en) = match (key, value) {
        ("drafter", "Assistant") => ("El modelo auxiliar de Google usa el contexto de Gemma para anticipar los siguientes tokens.", "Google’s companion model uses Gemma’s context to predict the next tokens."),
        ("drafter", "DSpark") => ("Propone un bloque de tokens en una sola pasada. El modelo principal comprueba el bloque.", "Predicts a block of tokens in one pass for the main model to check."),
        ("drafter", "DFly2") => ("El predictor de Hy4 propone varios tokens juntos a partir del texto ya procesado.", "Hy4’s predictor uses the text processed so far to propose several tokens together."),
        ("drafter", "DFlash 2" | "dflash2") => ("Propone bloques de tokens en paralelo. Puede acelerar la generación si hay suficiente VRAM.", "Predicts blocks of tokens in parallel. It can speed up generation when VRAM is available."),
        ("drafter", "mtp") if family.is_some_and(|f| f.drafter.is_empty()) =>
            ("Usa capas del modelo para anticipar tokens. Suele dejar más VRAM libre que DFlash 2.", "Uses the model’s own layers to predict tokens. Usually leaves more VRAM free than DFlash 2."),
        ("drafter", "MTP" | "mtp") => ("Usa capas del propio modelo para anticipar tokens.", "Uses the model’s own layers to predict tokens."),
        ("drafter", "off") => ("Solo genera el modelo principal. Prueba esta opción para comparar la velocidad.", "Only the main model generates tokens. Try this to compare speed."),
        ("kv", "int8") => ("Guarda datos como enteros de 8 bits para ahorrar memoria.", "Stores data as 8-bit integers to save memory."),
        ("kv", "fp8") => ("Usa números de 8 bits con coma flotante para reducir el consumo de memoria.", "Uses 8-bit floating point numbers to reduce memory use."),
        ("kv", "fp16") => ("Conserva más precisión y ocupa más memoria por token.", "Retains more precision and uses more memory per token."),
        ("kv", "nvfp4") if family.is_some_and(|f| f.is_muse_glimmer()) =>
            ("Las capas globales guardan la caché en 4 bits y las de ventana siguen en fp16. Cabe mucho más contexto con poca pérdida de precisión.", "Global layers store the cache in 4 bits and window layers stay in fp16. Fits far more context with little loss of precision."),
        ("kv", "nvfp4" | "q4_0") => ("Comprime a 4 bits. Permite más contexto a costa de precisión.", "Compresses to 4 bits. Makes room for more context at the cost of precision."),
        ("kv", "k8v4") => ("Claves de 8 bits y valores de 4. Mantén toda la caché en la GPU.", "8-bit keys and 4-bit values. Keep the whole cache on the GPU."),
        ("kv", "k8v5") => ("Claves de 8 bits y valores de 5. Formato experimental.", "8-bit keys and 5-bit values. Experimental format."),
        ("vision", "off") => ("Desactiva la lectura de imágenes y páginas escaneadas.", "Disables image and scanned page input."),
        ("vision", "dynamic") => ("Usa temporalmente la GPU para leer imágenes. Puede reservar RAM para el lector.", "Temporarily uses the GPU to read images. May reserve RAM for the encoder."),
        ("vision", "cpu") => ("Lee las imágenes con el procesador. Ahorra VRAM, pero tarda más.", "Reads images on the CPU. Saves VRAM but takes longer."),
        ("vision", v) if v.parse::<u32>().is_ok() => ("Usa esa GPU para leer imágenes.", "Uses that GPU to read images."),
        ("ple_io", "direct") => ("Lee la tabla del disco cuando hace falta. Conviene con un SSD y poca RAM.", "Reads the table from disk on demand. Useful with an SSD and limited RAM."),
        ("ple_io", "ram") => ("Carga toda la tabla en RAM. Evita accesos al disco si hay memoria suficiente.", "Loads the whole table into RAM to avoid disk reads when memory permits."),
        ("gpu_mode", "") => ("Usa una sola GPU.", "Use a single GPU."),
        ("gpu_mode", "peer" | "split") if family.is_some_and(|f| !f.shared_gpu_mode(value)) =>
            ("Este modelo no admite ese reparto.", "This model does not support this layout."),
        ("gpu_mode", "peer") if family.is_some_and(|f| f.dense()) =>
            ("Una segunda tarjeta ayuda con la lectura de textos largos si el modelo lo admite.", "A second card helps process long prompts if the model supports it."),
        ("gpu_mode", "peer") => ("La GPU principal ejecuta el modelo y las demás ayudan con los expertos.", "The main GPU runs the model and the others help with experts."),
        ("gpu_mode", "split") => ("Distribuye las capas entre tarjetas compatibles.", "Divides layers between compatible cards."),
        ("gpu_mode", "tensor") => ("Divide cada capa entre tarjetas. Ningún modelo lo admite todavía en Basalt.", "Divides each layer across cards. No model supports it in Basalt yet."),
        ("gpu_mode", "pool") => ("Carga una copia por tarjeta para repartir las peticiones.", "Loads a copy on each card to share requests."),
        ("listen", "127.0.0.1") => ("Solo las aplicaciones de este equipo pueden conectarse.", "Only applications on this computer can connect."),
        ("listen", "0.0.0.0") => ("Escucha en todas las interfaces. Configura una clave de API antes de permitir conexiones externas.", "Listens on all interfaces. Set an API key before allowing external connections."),
        ("idle_unload", "") => ("Mantiene el modelo en memoria aunque no reciba peticiones.", "Keeps the model in memory even when idle."),
        ("idle_unload", "300") => ("Libera memoria pronto para otras aplicaciones.", "Free memory soon for other applications."),
        ("idle_unload", "900") => ("Permite pausas cortas entre consultas.", "Allow short breaks between requests."),
        ("idle_unload", "1800") => ("Mantiene el modelo listo mientras revisas una respuesta larga.", "Keep the model ready while reviewing a long reply."),
        ("idle_unload", "3600") => ("Evita recargas si vuelves al chat de vez en cuando.", "Avoid frequent reloads if you return to chat occasionally."),
        ("idle_unload", _) => ("Libera la memoria tras ese tiempo de inactividad.", "Frees memory after this much idle time."),
        (_, "") => ("Basalt elige el valor al arrancar.", "Basalt chooses the value at startup."),
        _ => ("Valor personalizado. Comprueba que tu versión de Basalt lo admite.", "Custom value. Check that your Basalt version supports it."),
    };
    if lang == Lang::Es { es } else { en }
}

/// Describe the options actually presented by Config::choices_for, including single-drafter defaults.
pub fn launch_help(
    lang: Lang,
    o: &crate::config::LaunchOption,
    choices: &[crate::config::Choice],
    family: Option<&crate::family::Family>,
    limits: &crate::config::Limits,
) -> String {
    if !o.help.trim().is_empty() {
        return o.help.clone();
    }
    let tr = |es: &'static str, en: &'static str| if lang == Lang::Es { es } else { en };
    let key = o.key.as_str();
    if family.is_some_and(|f| f.ignores(key)) {
        return match key {
            "ple_io" => tr("Este modelo no usa una tabla de n-gramas. No tienes que elegir entre disco y RAM.", "This model uses no n-gram table. There is no need to choose between disk and RAM."),
            "kv_resident" => tr("Este modelo no permite trasladar parte de la caché a la RAM. Reduce el contexto si falta VRAM.", "This model cannot move part of the cache to RAM. Reduce context if VRAM is tight."),
            _ => tr("Este modelo no admite guardar un perfil de uso de expertos.", "This model cannot save an expert usage profile."),
        }.into();
    }
    let nano = family.is_some_and(|f| f.is_mistral_nano());
    let mut text = match key {
        "context" => tr("Los mensajes, los archivos y la respuesta comparten este límite de tokens. Un contexto más largo necesita más memoria.", "Messages, files and the reply share this token limit. Longer contexts need more memory."),
        "drafter" => tr("El drafter anticipa tokens y el modelo principal los comprueba juntos. La velocidad depende del texto y de la memoria disponible.", "The drafter predicts tokens and the main model checks them together. Speed depends on the text and available memory."),
        "kv" if nano => tr("La caché guarda el contexto. En Mistral 5 Nano ambos formatos ocupan lo mismo. Basalt usa fp8 de forma predeterminada.", "The cache stores context. Both formats use the same space on Mistral 5 Nano. Basalt defaults to fp8."),
        "kv" => tr("La caché KV guarda información del texto ya leído. Si falta memoria, prueba un formato más compacto o acorta el contexto.", "The KV cache stores information from text already read. If memory is tight, try a smaller format or shorten the context."),
        "vision" if family.is_some_and(|f| !f.accepts("vision", "dynamic")) => tr("Este modelo solo admite texto. Para leer imágenes, elige un modelo con visión.", "This model only accepts text. Choose a vision model to read images."),
        "vision" => tr("Elige cómo leer imágenes y páginas escaneadas.", "Choose how to read images and scanned pages."),
        "ple_io" => tr("La tabla de n-gramas contiene información sobre secuencias de tokens. Elige dónde consultarla.", "The n-gram table stores information about token sequences. Choose where to read it from."),
        "vram_reserve" => tr("Deja memoria libre en la GPU para cálculos temporales y otros programas. Si el controlador empieza a mover datos a la RAM, aumenta la reserva.", "Leave GPU memory free for temporary work and other programs. Increase the reserve if the driver starts moving data to RAM."),
        "ram_reserve" => tr("Memoria que Basalt deja libre para el sistema. Auméntala si necesitas usar otras aplicaciones. Si falta memoria para el modelo, la carga puede fallar.", "Memory Basalt leaves for the system. Raise it to run other apps alongside Basalt. The model may fail to load if too little memory remains."),
        "resident_budget" if nano => return tr("Mistral 5 Nano mantiene todos los expertos en RAM, incluso los que copia a la GPU. Bajar este límite no reduce la memoria que necesita.", "Mistral 5 Nano keeps every expert in RAM, including those copied to the GPU. Lowering this limit cannot reduce that requirement.").into(),
        "resident_budget" if family.is_some_and(|f| f.dense()) => return tr("Este modelo es denso. No tiene expertos que repartir entre la GPU y la RAM.", "This is a dense model. There are no experts to distribute between GPU and RAM.").into(),
        "resident_budget" if family.is_some_and(|f| !f.experts_outside) => return tr("Los expertos de este modelo deben caber en la GPU. Reservar más RAM no permite trasladarlos.", "This model’s experts must fit on the GPU. Reserving more RAM cannot move them there.").into(),
        "resident_budget" => tr("Limita la RAM dedicada a expertos. En automático, Basalt calcula cuánto cabe. Un límite bajo puede aumentar las lecturas del disco o impedir la carga.", "Limits RAM used for experts. On auto, Basalt calculates how much fits. A low limit may increase disk reads or prevent loading."),
        "checkpoint_pool" => tr("Reserva RAM para retomar una conversación sin procesar todo el texto de nuevo. Reduce el valor si queda poca memoria.", "Sets aside RAM to resume conversations without processing all the text again. Lower it if memory is tight."),
        "kv_resident" => tr("Elige cuántos tokens quedan en la GPU. El resto usa RAM y puede ralentizar la respuesta. Al extremo derecho, toda la caché queda en la GPU.", "Choose how many tokens stay on the GPU. The rest use RAM and may slow replies. At the right end, all tokens stay on the GPU."),
        "profile_save" if o.value.trim().is_empty() => tr("Sin archivo, Basalt usa el perfil de serie. Elige dónde guardar qué expertos usas más para darles prioridad en la GPU al volver a arrancar.", "With no file, Basalt uses the built-in profile. Choose a file to remember frequently used experts and give them priority on the GPU at the next start."),
        "profile_save" => tr("Basalt guarda en el archivo elegido qué expertos usas más. Al volver a arrancar, los coloca primero en la GPU. Borra la ruta para volver al perfil de serie.", "Basalt saves frequently used experts in the selected file and puts them on the GPU first at the next start. Clear the path to use the built-in profile."),
        "max_running" if family.is_some_and(|f| f.single_slot()) => tr("ERNIE procesa una petición por turno. Deja el valor predeterminado para que Basalt acepte el arranque.", "ERNIE processes one request at a time. Leave the default so Basalt can start."),
        "max_running" => tr("Peticiones simultáneas, de 1 a 64 según el modelo. Las demás esperan. Deja 1 para un solo chat. Aumentarlo reserva más memoria al arrancar.", "Concurrent requests, from 1 to 64 depending on the model. Others wait. Leave at 1 for a single chat. Higher values reserve more memory at startup."),
        "conv_ram" => tr("Conserva en RAM el estado de conversaciones inactivas para retomarlas antes. Usa 0 para desactivarlo.", "Keeps idle conversation state in RAM for faster resumption. Set to 0 to disable."),
        "conv_disk" => tr("Guarda el estado de conversaciones largas en la caché de Basalt para reutilizarlo tras reiniciar. Usa 0 para desactivar la escritura en disco.", "Saves long conversation state in Basalt’s cache for reuse after restart. Set to 0 to disable disk storage."),
        "alias" if o.value.trim().is_empty() => tr("Los clientes ven el nombre incluido en el modelo. Escribe un alias para usar otro nombre en la API.", "Clients see the name stored in the model. Enter an alias to use another name in the API."),
        "alias" => tr("Usa este alias al pedir el modelo desde otro programa. Deja el campo vacío para recuperar el nombre original.", "Use this alias when requesting the model from another app. Clear it to restore the original name."),
        "port" => tr("Los clientes deben usar el mismo puerto que Basalt. Si ya está ocupado, elige uno libre y actualiza la dirección de tus clientes.", "Clients must use the same port as Basalt. If it is busy, choose a free port and update your clients’ addresses."),
        "listen" => tr("Elige quién puede conectarse a Basalt.", "Choose who can connect to Basalt."),
        "api_key_file" if o.value.trim().is_empty() => tr("Para usar una clave de API, elige un archivo de texto con la clave en la primera línea. Los demás clientes deberán enviar la misma clave para conectarse.", "To use an API key, select a text file with the key on its first line. Other clients must send the same key to connect."),
        "api_key_file" => tr("Magma lee la primera línea del archivo para conectarse. En esta opción solo guarda la ruta. Protege el archivo para impedir que otras personas lean la clave.", "Magma reads the first line of the file to connect. This setting stores only the file path. Protect the file to prevent others from reading the key."),
        "idle_unload" => tr("El servidor sigue activo. Tras liberar la RAM y la VRAM, la siguiente petición vuelve a cargar el modelo y puede tardar más.", "The server stays active. After RAM and VRAM are freed, the next request reloads the model and may take longer."),
        "gpu" => tr("Usa los números de nvidia-smi. Por ejemplo, 0 para una tarjeta, 0,1 para dos o all para todas. La primera es la principal. Con varias, elige también un modo.", "Use nvidia-smi numbers. Enter 0 for one card, 0,1 for two or all for every card. The first is primary. With several cards, choose a mode as well."),
        "gpu_mode" => tr("Con una sola tarjeta deja el valor por defecto. Con varias, elige cómo repartir el trabajo.", "With one card, leave the default. With several, choose how to share the work."),
        _ => return String::new(),
    }.to_owned();
    let tokens = |n: u64| crate::config::format_amount(&n.to_string(), "tokens");
    if key == "context" {
        if let Some(f) = family {
            text.push_str(&format!("\n{} {} tokens.", tr("El modelo admite hasta", "The model supports up to"), tokens(f.max_context)));
        }
        if o.widget == "slider" {
            let stops: Vec<_> = o.slider_stops().into_iter().filter(|n| family.is_none_or(|f| *n <= f.max_context)).map(tokens).collect();
            if !stops.is_empty() {
                text.push_str(&format!("\n{} {}.", tr("Marcas del control", "Slider stops"), stops.join(", ")));
            }
            return text;
        }
    } else if o.widget == "range" {
        let amount = |n: u64| crate::config::format_amount(&n.to_string(), &o.range.unit);
        text.push_str(&format!("\n{}–{}", amount(o.range.min), amount(o.range.top(limits))));
    } else if key == "port" {
        if let Ok(port) = o.value.parse::<u16>() {
            text.push_str(&format!("\nhttp://127.0.0.1:{port}/v1"));
        }
    }
    for choice in choices {
        let label = choice_label(lang, key, choice);
        let value = if key == "drafter" && choice.value.is_empty() {
            family.map_or("", |f| f.drafter)
        } else {
            &choice.value
        };
        let explanation = choice_help(lang, key, value, family);
        text.push_str(&format!("\n• {label}: {explanation}"));
    }
    text
}

/// Help of Extra arguments for the warnings under them: the API key written there, and any other (unknown or repeated flags).
pub fn extra_args_help(lang: Lang, key_written: bool, other_warnings: bool) -> String {
    match (key_written, other_warnings) {
        (false, false) => t(lang, "extra_args_note").into(),
        (false, true) => t(lang, "extra_args_warning").into(),
        (true, false) => t(lang, "extra_args_key_help").into(),
        (true, true) => format!("{}\n\n{}", t(lang, "extra_args_warning"), t(lang, "extra_args_key_help")),
    }
}

#[cfg(test)]
mod help_tests {
    use super::*;
    use crate::config::{Config, Limits};

    fn help(c: &Config, key: &str, lang: Lang) -> String {
        let o = c.option(key).unwrap();
        launch_help(lang, o, &c.choices_for(o), c.family(), &Limits::default())
    }

    #[test]
    fn explanations_follow_the_menu_on_model_and_language_changes() {
        let mut c = Config::default();
        for (model, expected) in [
            ("Gemma-4-26B", "Assistant"), ("Gemma-4-12B", "Assistant"), ("Gemma-4-31B", "Assistant"),
            ("DeepSeek-V4.1", "DSpark"), ("Inkling-2-Mini", "DSpark"), ("ERNIE-5.5", "DSpark"),
            ("Hy4-flash", "DFly2"), ("Mistral-5-Nano", "MTP"), ("Qwen3.6-35B", "MTP"),
            ("Qwen3.8-FN", "MTP"), ("Qwen3.8-Flash-Next", "MTP"), ("Qwen3.8-27B", "DFlash 2"),
            ("Qwen4-35B", "DFlash 2"), ("custom", "DFlash 2"), ("Muse-Glimmer-1.5-30B", "DFlash 2"), ("Gemma-4-26B", "Assistant"),
        ] {
            c.use_model(&format!("{model}.basalt"));
            for lang in [Lang::Es, Lang::En] {
                let draft = help(&c, "drafter", lang);
                assert!(draft.contains(expected), "{model}: {draft}");
                assert!(draft.contains(if lang == Lang::Es { "Sin drafter" } else { "No drafter" }));
                for o in &c.options {
                    let text = help(&c, &o.key, lang);
                    assert!(!text.is_empty() && !text.contains("Valor personalizado") && !text.contains("Custom value"), "{model} {}: {text}", o.key);
                    if o.widget == "slider" || c.family().is_some_and(|f| f.ignores(&o.key)) {
                        continue;
                    }
                    let choices = c.choices_for(o);
                    let labels: Vec<_> = choices.iter().map(|ch| choice_label(lang, &o.key, ch)).collect();
                    let bullets: Vec<_> = text.lines().filter_map(|s| s.strip_prefix("• ")?.split_once(':').map(|p| p.0)).collect();
                    assert_eq!(bullets, labels, "{model} {}", o.key);
                }
            }
        }
    }

    #[test]
    fn unavailable_features_limits_and_custom_help() {
        let mut c = Config::default();
        c.use_model("Gemma-4-12B.basalt");
        assert!(!help(&c, "vision", Lang::Es).contains("dynamic"));
        assert!(!help(&c, "drafter", Lang::Es).contains("DFlash"));
        assert!(!help(&c, "kv", Lang::En).contains("int8"));
        assert!(help(&c, "context", Lang::Es).contains("256K"));
        c.use_model("Mistral-5-Nano.basalt");
        assert!(!help(&c, "gpu_mode", Lang::Es).contains("split"));
        assert!(help(&c, "vision", Lang::En).contains("dynamic"));
        assert!(!help(&c, "vision", Lang::En).contains("cpu"));
        let o = c.option("ram_reserve").unwrap();
        let limits = Limits { ram_mib: Some(8192), ..Default::default() };
        assert!(launch_help(Lang::Es, o, &[], c.family(), &limits).contains("4096 MB"));
        // Basalt 0.10.0: no version named, and Muse Glimmer's own limits
        let gemma = crate::family::of("Gemma-4-26B.basalt");
        for lang in [Lang::Es, Lang::En] {
            for (mode, family) in [("tensor", None), ("peer", gemma), ("split", gemma)] {
                assert!(!choice_help(lang, "gpu_mode", mode, family).contains("Basalt 0."), "{mode}");
            }
        }
        c.use_model("Muse-Glimmer-1.5-30B-NVFP4.basalt");
        let modes = help(&c, "gpu_mode", Lang::En);
        assert!(modes.contains("split") && !modes.contains("peer") && !modes.contains("experts"), "{modes}");
        assert!(help(&c, "kv", Lang::Es).contains("ventana") && help(&c, "kv", Lang::En).contains("window"));
        assert!(help(&c, "resident_budget", Lang::En).contains("dense"));
        let context = help(&c, "context", Lang::En);
        assert!(context.contains(&crate::config::format_amount("1048576", "tokens")), "{context}");
        c.options.iter_mut().find(|o| o.key == "drafter").unwrap().help = "Custom help".into();
        assert_eq!(help(&c, "drafter", Lang::En), "Custom help");
    }

    /// E10, with the texts the owner approved (2026-12-20).
    #[test]
    fn api_key_help_and_the_key_in_extra_arguments() {
        let mut c = Config::default();
        assert!(help(&c, "api_key_file", Lang::Es).starts_with("Para usar una clave de API, elige un archivo"));
        assert!(help(&c, "api_key_file", Lang::En).starts_with("To use an API key, select a text file"));
        c.set("api_key_file", "key.txt".into());
        assert!(help(&c, "api_key_file", Lang::Es).contains("En esta opción solo guarda la ruta."));
        assert!(help(&c, "api_key_file", Lang::En).contains("This setting stores only the file path."));
        for lang in [Lang::Es, Lang::En] {
            let (note, warning, key) = (t(lang, "extra_args_note"), t(lang, "extra_args_warning"), t(lang, "extra_args_key_help"));
            assert!(note.ends_with(if lang == Lang::Es { "usa la opción «Clave API»." } else { "use the “API key” setting." }));
            assert_eq!(extra_args_help(lang, false, false), note);
            assert_eq!(extra_args_help(lang, false, true), warning);
            assert_eq!(extra_args_help(lang, true, false), key);
            assert_eq!(extra_args_help(lang, true, true), format!("{warning}\n\n{key}"));
        }
        assert_eq!(t(Lang::Es, "extra_args_key"), "La clave de API está escrita en los argumentos extra.");
        assert_eq!(t(Lang::En, "extra_args_key"), "The API key is written in the extra arguments.");
    }
}

pub fn close_help(lang: Lang) -> &'static str {
    match (lang, crate::platform::has_tray()) {
        (Lang::Es, false) => "Qué hace la X de la ventana mientras Basalt está en marcha. Con Basalt detenido, siempre cierra la app.\n\
            \n\
            • Detenerlo y salir: libera el modelo, guarda el perfil de expertos, detiene Basalt y cierra la app.\n\
            • Salir sin detenerlo: cierra la app y deja Basalt sirviendo, para liberar la memoria de la app. Para detenerlo, vuelve a abrirla.",
        (Lang::Es, true) => "Qué hace la X de la ventana mientras Basalt está en marcha. Con Basalt detenido, siempre cierra la app.\n\
            \n\
            • A la bandeja: la app sigue junto al reloj; clic en su icono para volver. Basalt sigue en marcha.\n\
            • Detenerlo y salir: libera el modelo, guarda el perfil de expertos, detiene Basalt y cierra la app.\n\
            • Salir sin detenerlo: cierra la app y deja Basalt sirviendo, para liberar la memoria de la app. Para detenerlo, vuelve a abrirla.",
        (Lang::En, false) => "What the window's X does while Basalt runs. With Basalt stopped, it always closes the app.\n\
            \n\
            • Stop it and quit: unloads the model, saves the expert profile, stops Basalt and quits the app.\n\
            • Quit, leave it on: quits the app and leaves Basalt serving, to free the app's memory. To stop it, open the app again.",
        (Lang::En, true) => "What the window's X does while Basalt runs. With Basalt stopped, it always closes the app.\n\
            \n\
            • To the tray: the app stays by the clock; click its icon to come back. Basalt keeps running.\n\
            • Stop it and quit: unloads the model, saves the expert profile, stops Basalt and quits the app.\n\
            • Quit, leave it on: quits the app and leaves Basalt serving, to free the app's memory. To stop it, open the app again.",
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
        "ple_io" => ("Tabla n-gram", "N-gram table"),
        "vram_reserve" => ("Reserva VRAM", "VRAM reserve"),
        "ram_reserve" => ("Reserva RAM", "RAM reserve"),
        "resident_budget" => ("Expertos RAM", "Experts RAM"),
        "checkpoint_pool" => ("Checkpoints", "Checkpoints"),
        "kv_resident" => ("KV en VRAM", "KV in VRAM"),
        "profile_save" => ("Perfil", "Profile"),
        "max_running" => ("Simultáneas", "Concurrent"),
        "conv_ram" => ("Chats en RAM", "Chats in RAM"),
        "conv_disk" => ("Chats en disco", "Chats on disk"),
        "alias" => ("Alias", "Alias"),
        "listen" => ("Acceso", "Access"),
        "api_key_file" => ("Clave API", "API key"),
        "idle_unload" => ("Liberar modelo", "Auto-unload"),
        "close_action" => ("Al cerrar con Basalt en marcha", "On close, with Basalt running"),
        "gpu" => ("GPU", "GPU"),
        "gpu_mode" => ("Modo GPU", "GPU mode"),
        _ => return None,
    })
}

/// Standard (Spanish, English) label of a choice value that has words in it.
pub fn standard_choice_label(key: &str, value: &str) -> Option<(&'static str, &'static str)> {
    match value {
        "tray" => Some(("A la bandeja", "To the tray")),
        "stop" => Some(("Detenerlo y salir", "Stop it and quit")),
        "leave" => Some(("Salir sin detenerlo", "Quit, leave it on")),
        "" if key == "idle_unload" => Some(("Nunca", "Never")),
        "300" => Some(("5 minutos", "5 minutes")),
        "900" => Some(("15 minutos", "15 minutes")),
        "1800" => Some(("30 minutos", "30 minutes")),
        "3600" => Some(("1 hora", "1 hour")),
        "off" => Some(("Sin drafter", "No drafter")),
        "" => Some(("Por defecto", "Default")),
        "127.0.0.1" => Some(("Solo este equipo", "This PC only")),
        "0.0.0.0" => Some(("Red local", "Local network")),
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

pub const VERSION_FOLDER_EXISTS: &str = "the folder for this version already exists";

/// Why something failed, when it is told in English by the app itself or by what it uses: the usual reasons, in words anybody
/// would use. Anything else stays as it is (those of Windows already come in its language).
pub fn reason(lang: Lang, text: &str) -> String {
    if text == "multiple hard links" {
        return t(lang, "file_locked_linked").into();
    }
    const REASONS: &[(&str, &str, &str)] = &[
        (VERSION_FOLDER_EXISTS, "ya existe la carpeta de esta versión", VERSION_FOLDER_EXISTS),
        ("unverified runtime folder", "Magma no puede verificar que la carpeta del entorno sea suya", "Magma cannot verify that it owns the runtime folder"),
        ("invalid download file", "el archivo de descarga no es válido", "invalid download file"),
        ("download destination busy", "otra operación está usando este destino", "another operation is using this destination"),
        ("SHA-256 mismatch", "el archivo descargado no es el publicado", "the downloaded file is not the published one"),
        ("closed early", "se ha cortado la conexión", "the connection was cut"),
        ("Dns Failed", "no hay conexión a Internet", "there is no Internet connection"),
        ("Connection Failed", "no se ha podido conectar", "it could not connect"),
        ("timed out", "ha tardado demasiado en responder", "it took too long to answer"),
        ("timeout", "ha tardado demasiado", "it took too long"),
        ("HTTP 429", "demasiadas consultas seguidas: prueba dentro de un rato", "too many requests: try again in a while"),
        ("HTTP 5", "el servidor no responde bien: prueba más tarde", "the server is having trouble: try again later"),
        ("the release has no version", "la versión publicada no tiene número", "the published version has no number"),
        ("the new version does not start", "la versión nueva no arranca", "the new version does not start"),
        ("nothing to install", "no hay nada que instalar", "there is nothing to install"),
        ("unexpected address", "la descarga no viene del sitio esperado", "the download does not come from the expected place"),
        ("no uv.lock or requirements.txt", "esa versión no dice qué paquetes necesita", "that version does not say which packages it needs"),
        ("the CUDA packages do not have", "a los paquetes de CUDA les faltan archivos", "the CUDA packages lack some files"),
        ("response without tokens", "no ha llegado ninguna respuesta", "no reply arrived"),
    ];
    match REASONS.iter().find(|r| text.contains(r.0)) {
        Some(r) if lang == Lang::Es => r.1.into(),
        Some(r) => r.2.into(),
        None => text.into(),
    }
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
        "stopped" => s!("Detenido", "Stopped"),
        "starting" => s!("Cargando", "Loading"),
        "beginning" => s!("Iniciando", "Starting"),
        "restarting" => s!("Reiniciando", "Restarting"),
        "running" => s!("En marcha", "Running"),
        "idle" => s!("Servidor en línea, sin modelo cargado", "Server online, no model loaded"),
        // a server answers that is not, or not yet known to be, the configured Basalt (controller/server.rs)
        "unverified" => s!("Sin verificar", "Unverified"),
        "cli_status" => s!("0 si se verificó Basalt, 3 si no responde, 4 si responde sin verificar", "0 for verified Basalt, 3 if unreachable, 4 for an unverified responder"),
        "unverified_why" => s!("Hay un servidor en {address}, pero Magma no pudo verificar que sea el Basalt configurado.", "A server is answering at {address}, but Magma couldn't verify that it's the configured Basalt."),
        "unverified_hint" => s!("Revisa la carpeta (Ajustes → Instalación y versiones) y el puerto.", "Check the folder (Settings → Installation and versions) and the port."),
        "stop_unverified" => s!("Magma no pudo verificar qué proceso detener.", "Magma couldn't verify which process to stop."),
        "state_unknown" => s!("Estado desconocido", "Unknown state"),
        "state_unknown_why" => s!("Basalt responde, pero no se sabe si hay un modelo cargado.", "Basalt is answering, but Magma can't tell whether a model is loaded."),
        "key_missing" => s!("Se necesita una clave de API.", "An API key is required."),
        "understood" => s!("Entendido", "Got it"),
        "open_settings" => s!("Abrir ajustes", "Open settings"),
        "key_hint" => s!("Revisa «Clave API» en Ajustes → Basalt.", "Check \"API key\" in Settings → Basalt."),
        // steps of the load and of the stop, for the button (launcher.rs): 40 characters at most
        "load_settings" => s!("Leyendo los ajustes", "Reading the settings"),
        "load_avx2" => s!("Usando AVX-2 en la CPU", "Using AVX-2 on the CPU"),
        "load_plan" => s!("Planificando el reparto de pesos", "Planning weight allocation"),
        "load_experts" => s!("Repartiendo los expertos", "Distributing the experts"),
        "load_ram_free" => s!("Comprobando la RAM libre", "Checking free RAM"),
        "load_ssd" => s!("Algunos expertos se quedan en el SSD", "Some experts stay on the SSD"),
        "load_gpu" => s!("Cargando pesos en la GPU", "Loading weights into the GPU"),
        "load_ram" => s!("Cargando pesos en la RAM", "Loading weights into RAM"),
        "load_weights" => s!("Cargando los pesos del modelo", "Loading model weights"),
        "load_done" => s!("Pesos cargados", "Weights loaded"),
        "load_kv" => s!("Preparando la caché KV", "Preparing the KV cache"),
        "load_slots" => s!("Preparando las conversaciones", "Preparing the conversations"),
        "load_network" => s!("Abriendo a la red local", "Opening to the local network"),
        "load_restart" => s!("El motor ha fallado: reiniciándolo", "The engine failed: restarting it"),
        "load_failed" => s!("No se ha podido cargar", "It could not be loaded"),
        "load_other" => s!("Preparando Basalt", "Preparing Basalt"),
        "load_video_on" => s!("Vídeo activado", "Video on"),
        "load_video" => s!("Vídeo desactivado", "Video off"),
        "unload_busy" => s!("Esperando a que acabe la respuesta", "Waiting for the reply to finish"),
        "unload_ram" => s!("Liberando la RAM", "Freeing RAM"),
        "unload_vram" => s!("Liberando la VRAM", "Freeing VRAM"),
        "unload_close" => s!("Cerrando Basalt", "Closing Basalt"),
        "almost" => s!("Últimos preparativos…", "Almost ready…"),
        "pick_model" => s!("Elige un modelo", "Choose a model"),
        "model_short" => s!("Modelo", "Model"),
        "stopping" => s!("Deteniendo…", "Stopping…"),
        "error" => s!("Error", "Error"),
        // buttons
        "start" => s!("Iniciar Basalt", "Start Basalt"),
        "stop" => s!("Detener Basalt", "Stop Basalt"),
        "stopping_btn" => s!("Deteniendo…", "Stopping…"),
        "open_web" => s!("Abrir navegador", "Open browser"),
        // chat
        "chat" => s!("Chat", "Chat"),
        "chat_hello" => s!("¿En qué te ayudo?", "How can I help?"),
        "chat_write" => s!("Escribe un mensaje", "Write a message"),
        "chat_new" => s!("Nuevo chat", "New chat"),
        "chat_attach" => s!("Adjuntar", "Attach"),
        "chat_file" => s!("Archivo…", "File…"),
        "chat_folder" => s!("Carpeta…", "Folder…"),
        "folder_close" => s!("Quitar la carpeta del chat", "Remove the folder from the chat"),
        "folder_read" => s!("Solo leer", "Read only"),
        "folder_read_hint" => s!("El modelo puede ver los archivos, pero no cambiarlos", "The model can see the files, but not change them"),
        "folder_write" => s!("Leer y escribir", "Read and write"),
        "folder_write_hint" => s!("El modelo puede crear y cambiar archivos dentro de esta carpeta sin preguntar. Nunca borra ni ejecuta nada. Antes de editar un archivo se guarda una copia del original.", "The model can create and change files in this folder without asking. It never deletes or runs anything. A copy of the original is saved before editing a file."),
        "folder_mention" => s!("Añadirlo al mensaje", "Add it to the message"),
        "folder_open_file" => s!("Clic para abrirlo", "Click to open it"),
        "folder_file_missing" => s!("No se puede abrir {file}: ya no está ahí, o el sistema no deja leerlo.", "{file} cannot be opened: it is no longer there, or the system does not let it be read."),
        "folder_file_large" => s!("{file} es demasiado grande para verlo aquí.", "{file} is too large to see it here."),
        "folder_file_not_text" => s!("{file} no es un archivo de texto.", "{file} is not a text file."),
        "file_edit" => s!("Editar", "Edit"),
        "file_edit_hint" => s!("Abrir el archivo como está ahora, para cambiarlo a mano", "Open the file as it is now, to change it by hand"),
        "file_close" => s!("Cerrar el archivo", "Close the file"),
        "file_save_hint" => s!("Si lo guardas, los cambios que hizo el modelo en este archivo ya no se podrán deshacer.", "If you save it, the changes the model made to this file can no longer be undone."),
        "file_unsaved" => s!("Hay cambios sin guardar.", "There are unsaved changes."),
        "file_do_not_save" => s!("No guardar", "Don't save"),
        "file_changed" => s!("El archivo ha cambiado mientras lo editabas.", "The file has changed while you were editing it."),
        "file_gone" => s!("El archivo ya no está en la carpeta.", "The file is no longer in the folder."),
        "file_keep_mine" => s!("Guardar lo mío", "Save mine"),
        "file_load_new" => s!("Cargar el nuevo", "Load the new one"),
        "file_save_again" => s!("Guardarlo de nuevo", "Save it again"),
        "file_retry" => s!("Probar otra vez", "Try again"),
        "file_not_saved" => s!("No se pudo guardar el archivo. Tus cambios siguen en el editor.", "Couldn’t save the file. Your changes are still in the editor."),
        "file_save_access" => s!("Guardar cambiaría el propietario o los permisos. Magma dejó el archivo intacto. Tus cambios siguen en el editor.", "Saving would change ownership or permissions. Magma left the file untouched. Your changes are still in the editor."),
        "file_save_denied" => s!("Se denegó el acceso para escribir en el archivo. Tus cambios siguen en el editor.", "Write access to the file was denied. Your changes are still in the editor."),
        "file_save_attributes" => s!("Magma no puede conservar algunos atributos del archivo. Dejó el archivo intacto. Tus cambios siguen en el editor.", "Magma can’t preserve some file attributes. It left the file untouched. Your changes are still in the editor."),
        "file_save_metadata" => s!("Magma no puede conservar todos los datos asociados al archivo. Dejó el archivo intacto. Tus cambios siguen en el editor.", "Magma can’t preserve all the file’s additional data. It left the file untouched. Your changes are still in the editor."),
        "file_save_indexing" => s!("No se pudo confirmar la configuración de indexación. Tus cambios siguen en el editor.", "Magma couldn’t verify the indexing setting. Your changes are still in the editor."),
        "file_uncertain" => s!("No se pudo confirmar el guardado. Tus cambios siguen en el editor. Revisa el archivo antes de volver a intentarlo.", "Magma couldn’t confirm the save. Your changes are still in the editor. Check the file before trying again."),
        "file_reviewed" => s!("Ya lo he revisado", "I’ve checked the file"),
        "file_save_copy" => s!("Guardar una copia", "Save a copy"),
        "file_copy_word" => s!("copia", "copy"),
        "file_copy_where" => s!("Guardar una copia junto al original, con este nombre:", "Save a copy beside the original, with this name:"),
        "file_copy_where_in" => s!("Guardar una copia en {dir}, junto al original, con este nombre:", "Save a copy in {dir}, beside the original, with this name:"),
        "file_copy_help" => s!("Solo tú podrás abrir la copia. Se queda en la carpeta del proyecto, así que el modelo, git y otros programas que trabajen en ella podrán verla. Si el original tiene una marca de procedencia, la copia la conserva. En Windows también se respeta la exclusión de la indexación. El original no cambia.", "Only you will be able to open the copy. It stays in the project folder, so the model, git and other programs working there can see it. The copy keeps any origin information from the original. On Windows, it also keeps any indexing exclusion. The original doesn’t change."),
        "file_copy_confirm" => s!("Guardar la copia", "Save the copy"),
        "file_copy_collision" => s!("Ya existe un archivo con ese nombre. Elige otro.", "A file with that name already exists. Choose another name."),
        "file_copy_name" => s!("Tiene que ser un solo nombre, con la misma extensión que el original.", "Use a single name with the same extension as the original."),
        "file_copy_metadata" => s!("No se puede hacer una copia: el archivo tiene datos asociados que Magma no sabe conservar. Tus cambios siguen en el editor.", "A copy can’t be made: the file has attached data that Magma can’t preserve. Your changes are still in the editor."),
        "file_copy_unsafe" => s!("No se puede crear una copia segura en esta carpeta. Tus cambios siguen en el editor.", "A safe copy can’t be created in this folder. Your changes are still in the editor."),
        "file_copy_failed" => s!("No se pudo guardar la copia. Tus cambios siguen en el editor.", "Couldn’t save the copy. Your changes are still in the editor."),
        "file_copy_uncertain" => s!("No se pudo confirmar la copia. Revisa «{path}» antes de volver a intentarlo. Tus cambios siguen en el editor.", "Magma couldn’t confirm the copy. Check “{path}” before trying again. Your changes are still in the editor."),
        "file_copy_done" => s!("Se guardó la copia en «{path}». El original no cambió y tus cambios siguen aquí sin guardar.", "Copy saved to “{path}”. The original didn’t change, and your changes are still here, unsaved."),
        "file_copy_open" => s!("Abrir la copia", "Open the copy"),
        "file_copy_stay" => s!("Seguir aquí", "Stay here"),
        "file_copy_differs" => s!("La copia ya no tiene lo que escribiste, así que sigues aquí. Tus cambios siguen en el editor.", "The copy no longer has what you wrote, so you stay here. Your changes are still in the editor."),
        "file_read_only" => s!("Solo lectura", "Read only"),
        "file_locked_shape" => s!("Guardarlo desde aquí cambiaría su codificación o sus saltos de línea.", "Saving it from here would change its encoding or its line breaks."),
        "file_locked_size" => s!("Es demasiado grande para editarlo aquí.", "It is too large to edit it here."),
        "file_locked_own" => s!("Es de git o de Magma: cambiarlo a mano podría estropearlo.", "It belongs to git or to Magma: changing it by hand could break it."),
        "file_locked_linked" => s!("Este archivo puede tener otros nombres. Editarlo afectaría a todos ellos.", "This file may have other names. Editing it would affect all of them."),
        "folder_new_letter" => s!("N", "N"),
        "folder_changed_letter" => s!("C", "C"),
        "folder_count_read" => s!("{n} leídos", "{n} read"),
        "folder_count_read_1" => s!("1 leído", "1 read"),
        "folder_count_changed" => s!("{n} cambiados", "{n} changed"),
        "folder_count_changed_1" => s!("1 cambiado", "1 changed"),
        "folder_count_new" => s!("{n} nuevos", "{n} new"),
        "folder_count_new_1" => s!("1 nuevo", "1 new"),
        "folder_undo_all" => s!("Deshacer todo", "Undo all"),
        "folder_undo_edits" => s!("Deshacer ediciones", "Undo edits"),
        "folder_keep_new" => s!("Se conserva", "Kept"),
        "folder_retain_hint" => s!(
            "Los archivos nuevos se mueven a la carpeta de recuperación. Puedes abrirla desde el historial incluso después de borrar el chat.",
            "New files move to the recovery folder. You can open it from history even after deleting the chat."
        ),
        "folder_keep_new_hint" => s!(
            "En este chat puedes deshacer las ediciones. Los archivos nuevos se conservan en el proyecto.",
            "In this chat you can undo edits. New files stay in the project."
        ),
        "folder_undo" => s!("Deshacer", "Undo"),
        "folder_undone" => s!("Deshecho", "Undone"),
        "folder_not_undone" => s!("No se ha podido deshacer el cambio en {file}.", "Could not undo the change to {file}."),
        "folder_rollback" => s!("No se pudo verificar {file}. Se ha devuelto a su ubicación original.", "Could not verify {file}. It was moved back to its original location."),
        "folder_review" => s!("Deshacer se ha interrumpido. Revisa el archivo en {place}.", "Undo was interrupted. Check the file at {place}."),
        "folder_settled" => s!(
            "Ya estaba deshecho en la carpeta. Se ha marcado así, sin tocar nada.",
            "It was already undone in the folder. It is marked that way, without touching anything."
        ),
        "folder_settled_recovery" => s!(
            "Ya estaba deshecho en la carpeta. Se ha marcado así, sin tocar nada. Si era un archivo nuevo, puede estar en la carpeta de recuperación del historial.",
            "It was already undone in the folder. It is marked that way, without touching anything. If it was a new file, it may be in the recovery folder, in History."
        ),
        "folder_check" => s!("Revisar", "Review"),
        "folder_reading" => s!("Leyendo {file} …", "Reading {file} …"),
        "folder_writing" => s!("Escribiendo {file} …", "Writing {file} …"),
        "folder_looking" => s!("Mirando la carpeta…", "Looking through the folder…"),
        "folder_looked" => s!("Ha mirado la carpeta", "Looked through the folder"),
        "folder_read_one" => s!("Ha leído {file}", "Read {file}"),
        "folder_read_many" => s!("Ha leído {n} archivos", "Read {n} files"),
        "folder_created" => s!("Ha creado {file}", "Created {file}"),
        "folder_changed" => s!("Ha cambiado {file}", "Changed {file}"),
        "folder_searched" => s!("Búsqueda:", "Searched for"),
        "folder_listed" => s!("Contenido de", "Contents of"),
        "folder_failed" => s!("no se pudo", "failed"),
        "folder_missing" => s!("No se encuentra la carpeta {file}.", "Folder {file} was not found."),
        "folder_too_wide" => s!("{file} es demasiado grande para el modelo. Elige la carpeta de un proyecto.", "{file} is too big for the model. Choose a project folder."),
        "folder_recovery_private" => s!(
            "Elige otra carpeta. El modelo no puede acceder a la carpeta de recuperación de Magma ni a las carpetas que la contienen.",
            "Choose a different folder. The model cannot access Magma’s recovery folder or folders that contain it."
        ),
        "folder_repeated" => s!("{file} ya está en el entorno, o dentro de otra de sus carpetas.", "{file} is already in the workspace, or inside another of its folders."),
        "space" => s!("Entorno", "Workspace"),
        "spaces" => s!("Entornos", "Workspaces"),
        "space_hint" => s!("Una o varias carpetas en las que el modelo puede trabajar", "One or more folders the model can work in"),
        "space_none" => s!("Aún no hay entornos. Añade una carpeta.", "No workspaces yet. Add a folder."),
        "space_add" => s!("Añadir", "Add"),
        "space_add_hint" => s!("Elige una carpeta para crear un entorno", "Choose a folder to create a workspace"),
        "space_leave" => s!("Salir", "Leave"),
        "space_leave_hint" => s!("Seguir el chat sin carpetas", "Go on with the chat without folders"),
        "space_change" => s!("Editar", "Edit"),
        "space_edit" => s!("Editar entorno", "Edit workspace"),
        "space_name" => s!("Nombre", "Name"),
        "space_folders" => s!("Carpetas", "Folders"),
        "space_folder_out" => s!("Quitar del entorno; la carpeta no se borra", "Remove from the workspace; the folder is not deleted"),
        "space_add_folder" => s!("Añadir carpeta…", "Add a folder…"),
        "space_remove" => s!("¿Quitar?", "Remove?"),
        "space_remove_hint" => s!("Quitar de la lista; las carpetas no se borran", "Remove from the list; the folders are not deleted"),
        "space_not_saved" => s!("No se pudieron guardar los entornos: {error}", "Could not save the workspaces: {error}"),
        "git_missing" => s!("Git no está instalado en este equipo.", "Git is not installed on this computer."),
        "git_start" => s!("Iniciar git aquí", "Start git here"),
        "git_start_hint" => s!("Esta carpeta no tiene git. Pulsa para iniciarlo.", "This folder has no git. Click to start it."),
        "git_clean" => s!("Sin cambios pendientes", "Nothing to commit"),
        "git_dirty" => s!("Archivos con cambios sin commit: {n}", "Files with uncommitted changes: {n}"),
        "git_nothing" => s!("Sin cambios pendientes", "Nothing to commit"),
        "git_commit_menu" => s!("Hacer commit…", "Commit…"),
        "git_copy" => s!("Copiar nombre de la rama", "Copy the branch name"),
        "git_switch" => s!("Cambiar de rama", "Switch branch"),
        "set_git_switch_from_subfolder" => s!("Permitir cambiar de rama desde subcarpetas con confirmación", "Allow switching branches from subfolders with confirmation"),
        "git_switch_blocked" => s!("Para cambiar de rama, abre la raíz del repositorio o activa el cambio desde subcarpetas en Ajustes → Chat.", "To switch branches, open the repository root or enable switching from subfolders in Settings → Chat."),
        "git_switch_confirm" => s!("Cambiar a «{branch}» afecta a todo el repositorio, incluidos los archivos fuera de la carpeta abierta.\n\n{root}", "Switching to “{branch}” affects the entire repository, including files outside the open folder.\n\n{root}"),
        "git_commit" => s!("Commit", "Commit"),
        "git_commit_in" => s!("Commit en {branch}", "Commit to {branch}"),
        "git_changes" => s!("{n} archivos", "{n} files"),
        "git_changes_1" => s!("1 archivo", "1 file"),
        "git_gone_letter" => s!("B", "D"),
        "git_message" => s!("Qué has cambiado", "What you changed"),
        "git_committed" => s!("Commit hecho", "Committed"),
        "git_who" => s!("Git no sabe quién eres. Configura tu nombre y tu correo con git config --global user.name y user.email.", "Git does not know who you are. Set your name and email with git config --global user.name and user.email."),
        "git_would_lose" => s!("Al cambiar de rama se perderían cambios. Haz antes un commit.", "Switching branches would lose changes. Commit them first."),
        "folder_no_tools" => s!("Este modelo no puede trabajar con carpetas.", "This model cannot work with folders."),
        "diff_open" => s!("Ver los cambios al lado", "See the changes beside the chat"),
        "diff_close" => s!("Cerrar los cambios", "Close the changes"),
        "diff_next" => s!("Cambio siguiente", "Next change"),
        "diff_before" => s!("Cambio anterior", "Previous change"),
        "diff_same" => s!("{n} líneas sin cambios", "{n} unchanged lines"),
        "diff_same_1" => s!("1 línea sin cambios", "1 unchanged line"),
        "diff_more" => s!("Ver al lado las {n} líneas que faltan", "See the other {n} lines beside the chat"),
        "diff_whole" => s!("Clic para ver el archivo entero", "Click to see the whole file"),
        "folder_edited_note" => "(Note: I have edited by hand: {files}. Read them again before using or changing them.)",
        "folder_undone_note" => "(Note: I have undone your changes to: {files}. Read them again before changing them.)",
        "chat_camera" => s!("Foto con la cámara", "Photo with the camera"),
        "chat_history" => s!("Historial", "History"),
        "chat_history_off" => s!("El historial está desactivado en los ajustes", "History is turned off in the settings"),
        "chat_no_history" => s!("Todavía no hay chats guardados", "No saved chats yet"),
        "recovery_open" => s!("Abrir carpeta de recuperación", "Open recovery folder"),
        "recovery_review" => s!("Revisar carpeta de recuperación", "Review recovery folder"),
        "recovery_hint" => s!(
            "Puedes recuperar los archivos guardados aquí aunque hayas borrado el chat.",
            "You can recover files saved here even after deleting the chat."
        ),
        "recovery_unavailable" => s!("No se ha podido abrir la carpeta de recuperación.", "Could not open the recovery folder."),
        "chat_delete" => s!("¿Borrar?", "Delete?"),
        "yes" => s!("Sí", "Yes"),
        "no" => s!("No", "No"),
        "yesterday" => s!("ayer", "yesterday"),
        "months" => s!("ene feb mar abr may jun jul ago sep oct nov dic", "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec"),
        "chat_not_saved" => s!("No se pudo guardar el chat: {error}", "Could not save the chat: {error}"),
        "chat_not_opened" => s!("No se pudo abrir ese chat.", "Could not open that chat."),
        "chat_incognito" => s!("Incógnito: el chat no se guarda", "Incognito: the chat is not saved"),
        "chat_incognito_leave" => s!("Salir del modo incógnito: este chat se perderá", "Leave incognito mode: this chat will be lost"),
        "chat_incognito_title" => s!("Chat incógnito", "Incognito chat"),
        "chat_incognito_hint" => s!("No se guardará en el historial", "It will not be saved to the history"),
        "chat_incognito_disk" => s!("Basalt sí guardaría una conversación larga: «Chats en disco» está activado en los ajustes.", "Basalt would still store a long conversation: \"Chats on disk\" is turned on in the settings."),
        "chat_left" => s!("Queda un {n} % de contexto", "{n} % of the context left"),
        "chat_left_short" => s!("Queda un {n} %", "{n} % left"),
        "chat_full" => s!("El contexto está lleno", "The context is full"),
        "chat_carry_on" => s!("Continuar en otro", "Continue in a new chat"),
        "chat_carry_on_hint" => s!("El modelo resume esta conversación en un mensaje para empezar otro chat. Podrás repasarlo antes de enviarlo. Este chat se queda en el historial.", "The model summarizes this conversation in a message to start another chat. You can check it before sending it. This chat stays in the history."),
        "chat_summing_up" => s!("Resumiendo la conversación… {n}", "Summarizing the conversation… {n}"),
        "chat_summed_up" => s!("Repasa el resumen y envíalo para continuar", "Check the summary and send it to continue"),
        "chat_no_summary" => s!("No se pudo resumir la conversación.", "Could not summarize the conversation."),
        // (only the model reads it. In Spanish, Gemma 4 summed up in Spanish whatever the language of the conversation was)
        "chat_summary_prompt" => "This conversation will continue in a new chat, which will not see any of this one. Write the first message of that chat as if I were writing it: what I want to achieve, what has already been decided or found out, the essential data, names and pieces of code, where we are and what the next step is. Be complete but concise. Answer only with that message, without introducing it or commenting on it. Important: write it in the language I have been writing to you in throughout the conversation, even if it is not the language of these instructions.",
        "sec_colors" => s!("Colores", "Colors"),
        "theme_dark" => s!("Oscuro", "Dark"),
        "theme_light" => s!("Claro", "Light"),
        "theme_auto" => s!("Según el sistema", "Same as the system"),
        "set_color_blind" => s!("Colores para daltónicos", "Color-blind friendly colors"),
        "sec_chat_context" => s!("Contexto usado", "Context used"),
        "set_chat_tokens" => s!("En tokens", "In tokens"),
        "set_chat_percent" => s!("En porcentaje", "As a percentage"),
        "sec_chat_start" => s!("Al terminar de cargar Basalt", "When Basalt finishes loading"),
        "set_chat_start" => s!("Abrir el chat", "Open the chat"),
        "sec_chat_size" => s!("Tamaño del texto", "Text size"),
        "set_size_normal" => s!("Normal", "Normal"),
        "set_size_large" => s!("Grande", "Large"),
        "set_size_larger" => s!("Muy grande", "Extra large"),
        "sec_git_branch" => s!("Rama de los repositorios nuevos", "Branch of new repositories"),
        "set_git_branch_note" => s!("Nombre de la primera rama al iniciar git desde el chat. Los repositorios que ya existen no cambian, y la configuración de git de tu equipo tampoco.", "Name of the first branch when you start git from the chat. Existing repositories do not change, and neither do the git settings of your computer."),
        "sec_chat_instructions" => s!("Instrucciones para el modelo", "Instructions for the model"),
        "set_instructions_hint" => s!("Por ejemplo: responde en español y ve al grano.", "For example: answer in English and get to the point."),
        "set_instructions_note" => s!("Se envían al principio de cada conversación del chat de Magma, también en las de incógnito. Ocupan contexto: mejor unas pocas líneas.\nLos demás programas que usan Basalt no las reciben.", "They are sent at the start of every conversation in Magma's chat, incognito ones included. They use up context, so a few lines are best.\nOther programs that use Basalt do not receive them."),
        "set_chat_history" => s!("Guardar los chats en el historial", "Save chats to the history"),
        "chat_again" => s!("Repetir", "Try again"),
        "chat_edit" => s!("Editar pregunta", "Edit question"),
        "chat_editing" => s!("Editando la última pregunta", "Editing the last question"),
        "chat_paste" => s!("Pegar imagen", "Paste image"),
        "chat_paste_files" => s!("Pegar archivos", "Paste files"),
        "chat_photo" => s!("Haz la foto y se adjuntará sola", "Take the photo and it will be attached"),
        "chat_no_camera" => s!("No se pudo abrir la app Cámara de Windows.", "Could not open the Windows Camera app."),
        "chat_drop" => s!("Suelta para adjuntar", "Drop to attach"),
        "chat_drop_folder" => s!("Suelta para trabajar en esta carpeta", "Drop to work in this folder"),
        "chat_drop_hint" => s!("Puedes soltar aquí archivos, imágenes o una carpeta", "You can drop files, images or a folder here"),
        "chat_export" => s!("Exportar el chat", "Export the chat"),
        "chat_exported" => s!("Chat exportado", "Chat exported"),
        "chat_not_exported" => s!("No se pudo exportar el chat: {error}", "Could not export the chat: {error}"),
        "chat_import" => s!("Importar", "Import"),
        "chat_import_hint" => s!("Importar chats exportados", "Import exported chats"),
        "chat_import_title" => s!("Este chat casi llena el contexto", "This chat almost fills the context"),
        "chat_import_tight" => s!("{file} ocupa {used} tokens, el {part} del contexto ({total}). Quedará poco sitio para continuar.", "{file} takes {used} tokens, {part} of the context ({total}). There will be little room to go on."),
        "chat_import_over" => s!("{file} no se ha importado: ocupa {used} tokens y el contexto es de {total}.", "{file} was not imported: it takes {used} tokens and the context is {total}."),
        "chat_keep_title" => s!("¿Qué hacer con este chat?", "What about this chat?"),
        "chat_keep_text" => s!("Ocupa unos {used} tokens: el {part} del nuevo contexto ({total}).", "It takes about {used} tokens: {part} of the new context ({total})."),
        "chat_keep_tight" => s!("Ocupa unos {used} tokens: el {part} del nuevo contexto ({total}). Quedará poco sitio para continuar.", "It takes about {used} tokens: {part} of the new context ({total}). There will be little room to go on."),
        "chat_keep_over" => s!("Ocupa unos {used} tokens y no cabe en el nuevo contexto ({total}).", "It takes about {used} tokens and does not fit in the new context ({total})."),
        "chat_keep" => s!("Mantener el chat", "Keep the chat"),
        "chat_keep_new" => s!("Empezar uno nuevo", "Start a new one"),
        "chat_import_files" => s!("Chats de Magma", "Magma chats"),
        "chat_imported" => s!("Chat importado", "Chat imported"),
        "chat_not_imported" => s!("{file}: no es un chat exportado por Magma.", "{file}: not a chat exported by Magma."),
        "chat_context_of" => s!("Contexto: {tokens} tokens", "Context: {tokens} tokens"),
        "chat_context_over" => s!("No cabe en el contexto actual ({total})", "It does not fit in the current context ({total})"),
        "export_page" => s!("Página web", "Web page"),
        "export_you" => s!("Tú", "You"),
        "export_files" => s!("Archivos", "Files"),
        "export_changed" => s!("Archivos cambiados", "Files changed"),
        "chat_missing" => s!("No se encuentra {file}: se ha movido o borrado. Vuelve a adjuntarlo.", "{file} was not found: it was moved or deleted. Attach it again."),
        "file_missing" => s!("{file}: no se encuentra.", "{file}: not found."),
        "file_large" => s!("{file}: es demasiado grande (máximo {max} MB).", "{file}: too large ({max} MB at most)."),
        "file_no_images" => s!("{file}: ahora no se pueden leer imágenes. Hace falta un modelo con visión y tener activada «Visión» en los ajustes.", "{file}: images cannot be read right now. You need a model with vision, and \"Vision\" turned on in the settings."),
        "file_no_documents" => s!("{file}: esta versión de Basalt no lee documentos.", "{file}: this version of Basalt cannot read documents."),
        "file_audio" => s!("{file}: Basalt todavía no lee audio con ningún modelo.", "{file}: Basalt cannot read audio yet, with any model."),
        "file_video" => s!("{file}: el chat no admite vídeos.", "{file}: the chat does not support videos."),
        "file_unknown" => s!("{file}: no es texto, imagen, PDF, Word, Excel ni PowerPoint.", "{file}: not a text, image, PDF, Word, Excel or PowerPoint file."),
        "chat_code" => s!("código", "code"),
        "chat_context" => s!("Contexto usado / total, en tokens", "Context used / total, in tokens"),
        "chat_note" => s!("{tokens} tokens · primer token en {first} s", "{tokens} tokens · first token in {first} s"),
        "chat_thinking" => s!("Razonando… {time} s", "Thinking… {time} s"),
        "chat_thought" => s!("Ha razonado {time} s", "Thought for {time} s"),
        "chat_answer_now" => s!("Responde ya", "Answer now"),
        "chat_answer_now_hint" => s!("Deja de razonar y responde con lo que ha pensado hasta ahora", "Stop thinking and answer with what it has so far"),
        "chat_effort_hint" => s!("Razonamiento: cuánto piensa el modelo antes de responder. Un nivel más alto responde mejor a lo difícil, pero tarda más. Se aplica desde el siguiente mensaje.", "Thinking: how much the model thinks before answering. A higher level does better on hard questions, but takes longer. It applies from the next message."),
        "effort_none" => s!("Rápido", "Fast"),
        "effort_none_menu" => s!("Rápido, sin razonar", "Fast, no thinking"),
        "effort_on" => s!("Razonando", "Thinking"),
        "effort_minimal" => s!("Mínimo", "Minimal"),
        "effort_low" => s!("Bajo", "Low"),
        "effort_medium" => s!("Medio", "Medium"),
        "effort_high" => s!("Alto", "High"),
        "effort_xhigh" | "effort_max" => s!("Máximo", "Max"),
        "chat_waiting" => s!("Esperando: Basalt está con otra petición…", "Waiting: Basalt is busy with another request…"),
        "chat_reading" => s!("Leyendo {read} de {total} tokens…", "Reading {read} of {total} tokens…"),
        "chat_stopped" => s!("Basalt está detenido", "Basalt is stopped"),
        "chat_testing" => s!("Test en marcha: espera a que termine", "A test is running: wait for it to finish"),
        "chat_unreachable" => s!("Basalt no responde en {address}.", "Basalt does not answer at {address}."),
        "chat_unverified" => s!("Magma no pudo verificar que Basalt escucha en {address}. Se ha detenido el envío del chat.", "Magma couldn't verify that Basalt is listening at {address}. It stopped sending the conversation."),
        "chat_reply_limit" => s!("Se ha detenido la respuesta porque supera los 16 MiB.", "The reply was stopped because it exceeds 16 MiB."),
        "chat_cut" => s!("Se ha cortado la conexión con Basalt antes de terminar.", "The connection to Basalt was lost before it finished."),
        "chat_low_ram" => s!("Basalt ha detenido la respuesta porque casi no queda RAM libre. Cierra otros programas y vuelve a intentarlo, o baja la reserva de RAM en los ajustes.", "Basalt stopped the reply because there is hardly any free RAM left. Close other programs and try again, or lower the RAM reserve in the settings."),
        "chat_too_long" => s!(
            "La conversación ya no cabe en el contexto ({context}). Empieza un chat nuevo, acorta el mensaje o sube el contexto en los ajustes.",
            "The conversation no longer fits in the context ({context}). Start a new chat, shorten the message or raise the context in the settings."
        ),
        "chat_key" => s!("Basalt no acepta la clave de API de los ajustes.", "Basalt did not accept the API key in the settings."),
        "chat_other" => s!("Basalt no ha podido responder:", "Basalt could not answer:"),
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
        // (a launch option the selected Basalt does not list; {basalt}: "Basalt 0.8.0" or this_basalt, {place}: where versions are chosen)
        "unusable_why" => s!(
            "{basalt} no admite esta opción: no se usa al arrancar y no se puede cambiar.\n\nPara usarla, elige una versión que la admita en {place}. Lo que tenías guardado se conserva.",
            "{basalt} does not take this option: it is left out of the start and cannot be changed.\n\nTo use it, choose a version that takes it in {place}. What you had saved is kept."
        ),
        "this_basalt" => s!("Esta versión de Basalt", "This version of Basalt"),
        "address" => s!("Dirección", "Address"),
        "api" => s!("API", "API"),
        // menu
        "menu_show_status" => s!("Mostrar datos del servidor", "Show server data"),
        // installation
        "basalt_dir" => s!("Carpeta de Basalt", "Basalt folder"),
        "model" => s!("Modelo (.basalt)", "Model (.basalt)"),
        "log_dir" => s!("Carpeta de logs (vacío = <Basalt>/logs)", "Logs folder (empty = <Basalt>/logs)"),
        "checking" => s!("Comprobando…", "Checking…"),
        "all_ok" => s!("Todo en orden", "All good"),
        "not_found" => s!("no encontrado", "not found"),
        "tested_with" => s!("Probado con", "Tested with"),
        // tray
        "tray_copy_api" => s!("Copiar URL de la API", "Copy API URL"),
        "tray_quit_stop" => s!("Cerrar y detener Basalt", "Quit and stop Basalt"),
        "tray_quit" => s!("Cerrar", "Quit"),
        "tray_notice" => s!(
            "Basalt sigue en marcha. Magma queda en la bandeja del sistema, junto al reloj: clic para volver, clic derecho para detenerlo y cerrar.",
            "Basalt keeps running. Magma stays in the system tray, by the clock: click to come back, right-click to stop it and quit."
        ),
        // pre-start check and messages
        "pf_no_dir" => s!("No hay carpeta de Basalt configurada (Ajustes → Instalación y versiones)", "No Basalt folder set (Settings → Installation and versions)"),
        "pf_dir_missing" => s!("No existe la carpeta de Basalt", "Basalt folder not found"),
        "pf_no_exe" => s!("No encuentro bin/basalt dentro de la carpeta de Basalt", "bin/basalt not found in the Basalt folder"),
        "pf_exe_fails" => s!("El ejecutable de Basalt no responde a --version. Si le faltan Python o CUDA, se instalan desde «Versiones…»", "Basalt does not answer --version. If Python or CUDA are missing, \"Versions…\" installs them"),
        "pf_no_python" => s!("No existe el Python de Basalt", "Basalt's Python not found"),
        "pf_no_model" => s!("No hay modelo configurado", "No model set"),
        "pf_model_missing" => s!("No existe el modelo", "Model file not found"),
        "change_not_made" => s!("El cambio no se ha hecho.", "The change wasn't made."),
        "port_busy" => s!("El puerto ya está en uso", "The port is already in use"),
        "port_foreign" => s!("Magma no pudo verificar que Basalt escuchara en la dirección y el puerto configurados. Se ha cancelado el cierre.", "Magma couldn't verify that Basalt was listening at the configured address and port. Shutdown was canceled."),
        "skipped" => s!("Omitido (esta versión de Basalt no lo admite)", "Skipped (not supported by this Basalt version)"),
        "unknown_extra" => s!("Flags extra que esta versión no anuncia", "Extra flags this version does not list"),
        "busy_wait" => s!("Basalt está generando una respuesta; espero a que acabe…", "Basalt is generating a reply; waiting for it to finish…"),
        "unloading" => s!("Liberando el modelo…", "Unloading the model…"),
        "closing" => s!("Cerrando los procesos de Basalt…", "Closing Basalt's processes…"),
        "stopped_ok" => s!("Basalt detenido. VRAM y RAM liberadas.", "Basalt stopped. VRAM and RAM released."),
        "unload_key_rejected" => s!("Basalt detenido sin liberar el modelo: no aceptó la clave de API. Si atendía solicitudes, se han cortado, y puede que no se haya guardado el perfil de expertos.", "Basalt stopped without unloading the model: it did not accept the API key. Any requests in progress were cut off, and the expert profile may not have been saved."),
        "no_unload" => s!("No se pudo liberar el modelo limpiamente: el perfil de expertos puede no haberse guardado", "Could not unload cleanly: the expert profile may not have been saved"),
        "stop_failed" => s!("No se ha podido detener Basalt", "Could not stop Basalt"),
        "unload_unconfirmed" => s!("Basalt se ha detenido. Magma no pudo confirmar que se liberara el modelo.", "Basalt stopped. Magma couldn't confirm that the model was unloaded."),
        "still_listening" => s!("Algo sigue escuchando en el puerto", "Something still listens on the port"),
        "exited" => s!("Basalt terminó durante la carga", "Basalt exited while loading"),
        "end_vram" => s!(
            "Basalt se ha cerrado: el modelo no cabe en la VRAM con estos ajustes. Baja el contexto o elige una caché KV más pequeña.",
            "Basalt closed: the model does not fit in VRAM with these settings. Lower the context or choose a smaller KV cache."
        ),
        "end_memory" => s!(
            "Basalt se ha cerrado: el sistema no le ha dado la memoria que pedía. Cierra algún programa, o baja el contexto o los checkpoints.",
            "Basalt closed: the system did not give it the memory it asked for. Close some programs, or lower the context or the checkpoints."
        ),
        "end_option" => s!("Basalt no admite la opción {}. Quítala de los argumentos extra, en Ajustes → Basalt.", "Basalt does not support the option {}. Remove it from the extra arguments, in Settings → Basalt."),
        "end_key_both" => s!(
            "Basalt no acepta a la vez una clave escrita y un fichero de clave. Deja solo el fichero: quita --api-key de los argumentos extra, en Ajustes → Basalt.",
            "Basalt does not accept a written key and a key file together. Keep only the file: remove --api-key from the extra arguments, in Settings → Basalt."
        ),
        "end_key_blank" => s!(
            "La primera línea del fichero de la clave API está vacía, y Basalt lee la clave de ahí. Escribe la clave en esa línea.",
            "The first line of the API key file is empty, and Basalt reads the key from there. Write the key on that line."
        ),
        "end_says" => s!("Basalt dice:", "Basalt says:"),
        "ran_out_of_ram" => s!(
            "Basalt se ha cerrado: no quedaba RAM para terminar de cargar el modelo. Cierra algún programa y vuelve a iniciarlo.",
            "Basalt closed: there was not enough RAM left to finish loading the model. Close some programs and start it again."
        ),
        "not_running" => s!("Basalt no está en marcha", "Basalt is not running"),
        "ready" => s!("Listo", "Ready"),
        "version_differs" => s!("Versión distinta de la probada", "Version differs from the tested one"),
        // Auto / Test
        "testing" => s!("Ejecutando test", "Running test"),
        "test_running" => s!("Ejecutando test…", "Running test…"),
        "test_stop" => s!("Pulsa para detener", "Click to stop"),
        "test_measuring" => s!("midiendo", "measuring"),
        "test_unverified" => s!("Magma no pudo verificar que el servidor fuera el que inició para la prueba.", "Magma couldn't verify that the server was the one it started for the test."),
        "test_nothing" => s!("No hay nada que probar (revisa \"autotest.vary\" en el JSON)", "Nothing to test (check \"autotest.vary\" in the JSON)"),
        "test_cancelled" => s!("Test cancelado", "Test cancelled"),
        "test_all_failed" => s!("Ninguna combinación funcionó", "No combination worked"),
        "test_hint" => s!(
            "Arranca Basalt con varias combinaciones de drafter y caché KV, mide la velocidad de cada una y guarda la mejor para este modelo y esta versión de Basalt (la primera se repite, porque se mide con la caché del sistema aún fría). Si te sobra RAM, prueba también la tabla n-gram en ella. Las demás opciones de memoria no se miden: las calcula el ajuste automático. Tarda unos 4–5 min. Basalt tiene que estar detenido.",
            "Starts Basalt with several drafter and KV cache combinations, measures each one's speed and saves the best for this model and Basalt version (the first is repeated, since it runs with a cold system cache). With RAM to spare, it also tries the n-gram table there. The other memory options are not measured: the automatic settings calculate them. Takes about 4–5 min. Basalt must be stopped."
        ),
        // window with the results
        "results_title" => s!("Resultados del test", "Test results"),
        "results_basalt" => s!("Basalt {}", "Basalt {}"),
        "results_unknown_version" => s!("Versión de Basalt desconocida", "Unknown Basalt version"),
        "results_read_only" => s!(
            "Solo consulta. No se ha podido confirmar que este test corresponda a la versión de Basalt elegida.",
            "View only. Magma could not confirm that this test matches the selected Basalt version."
        ),
        "results_context" => s!("contexto", "context"),
        "results_mean" => s!("media", "mean"),
        "results_code" => s!("código", "code"),
        "results_prose" => s!("texto", "prose"),
        "results_load" => s!("carga", "load time"),
        "results_units" => s!(
            "Tokens por segundo al generar código y texto: cuanto más larga la barra, más rápido. Carga: segundos hasta tener el modelo listo.",
            "Tokens per second writing code and prose: the longer the bar, the faster. Load time: seconds until the model is ready."
        ),
        "results_failed" => s!("falló", "failed"),
        "results_low_ram" => s!("no quedaba RAM libre; cierra otros programas y repite el test", "there was no free RAM left; close other programs and run the test again"),
        "results_only" => s!("Es la única que terminó.", "It is the only one that finished."),
        "results_best" => s!("Recomendada", "Recommended"),
        "results_fastest" => s!("Es la más rápida.", "It is the fastest."),
        "results_tie" => s!(
            "Hay otra algo más rápida, pero por menos del {} %, que es el margen de error del test; en ese caso se prefiere la de más precisión y el drafter de serie.",
            "Another one is slightly faster, but by less than {} %, the test's margin of error; then the more precise one and the default drafter are preferred."
        ),
        "results_changes" => s!("Cambios en tus ajustes", "Changes to your settings"),
        "results_no_changes" => s!("Ninguno: ya tienes los valores recomendados.", "None: you already have the recommended values."),
        "results_close" => s!("Cerrar sin aplicar", "Close without applying"),
        "results_apply_start" => s!("Aplicar e iniciar", "Apply and start"),
        "results_apply" => s!("Aplicar recomendados", "Apply recommended"),
        "test_needs_stop" => s!("Detén Basalt antes de lanzar el test", "Stop Basalt before running the test"),
        "auto_hint_hw" => s!("Recomendación estimada por hardware", "Recommendation estimated from hardware"),
        "auto_hint_test" => s!("Recomendación del test con {}", "Recommendation from the test with {}"),
        "auto_hint_none" => s!("Aún no hay recomendación", "No recommendation yet"),
        "menu_limit" => s!("Límite de {}", "{} limit"),
        // settings view
        "settings_open" => s!("Ajustes", "Settings"),
        "settings_back" => s!("Volver", "Back"),
        "tab_basalt" => "Basalt",
        "tab_app" => s!("Aplicación", "Application"),
        "tab_install_short" => s!("Instalación", "Installation"),
        "tab_install" => s!("Instalación y versiones", "Installation and versions"),
        "limit_note" => s!("Este modelo admite hasta {max}. Recomendado en tu equipo: {best}, lo que cabe en la VRAM. Auto usa el recomendado.", "This model supports up to {max}. Recommended for your computer: {best}, which is what fits in VRAM. Auto uses the recommended one."),
        "limit_note_model" => s!("Este modelo admite hasta {max}.", "This model supports up to {max}."),
        "limit_note_all" => s!("Este modelo admite hasta {max}, y cabe entero en tu equipo.", "This model supports up to {max}, and your computer can hold all of it."),
        "sec_context_shared" => s!("Contexto al cambiar de modelo", "Context when changing models"),
        "context_own" => s!("El de cada modelo", "Each model keeps its own"),
        "context_shared" => s!("El mismo para todos", "The same for all"),
        "chat_models" => s!("Cambiar de modelo o de contexto", "Change the model or the context"),
        "chat_model_title" => s!("Modelo y contexto", "Model and context"),
        "chat_model_up_to" => s!("Hasta {max}", "Up to {max}"),
        "chat_model_best" => s!("recomendado {best}", "{best} recommended"),
        "chat_model_context" => s!("Contexto", "Context"),
        "chat_model_too_much" => s!("Puede no caber en la VRAM", "It may not fit in VRAM"),
        "chat_model_is_best" => s!("El máximo que cabe en la VRAM de tu equipo", "The most that fits in your computer's VRAM"),
        "chat_model_use_best" => s!("Usar {best}, el recomendado", "Use {best}, recommended"),
        "chat_model_too_much_hint" => s!(
            "Es más de lo recomendado en tu equipo: si la conversación llega a llenarlo, Basalt podría no poder seguir.",
            "It is more than recommended for your computer: if the conversation fills it up, Basalt may be unable to go on."
        ),
        "chat_restarting" => s!("Reiniciando Basalt", "Restarting Basalt"),
        "chat_model_restart" => s!("Reiniciar Basalt", "Restart Basalt"),
        "chat_model_note" => s!("Tarda medio minuto; el chat no se pierde", "Takes half a minute; the chat is kept"),
        "chat_model_same" => s!("Ya está en marcha así", "Already running like this"),
        "color_main" => s!("Principal", "Main"),
        "color_error" => s!("Error", "Error"),
        "color_good" => s!("Correcto", "OK"),
        "color_memory" => s!("Memoria fija", "Fixed memory"),
        "color_incognito" => s!("Incógnito", "Incognito"),
        "set_color_blind_note" => s!("Cambia los colores que se pueden confundir: el naranja y el cian de la interfaz, los errores, lo que está correcto o en uso, las barras de memoria y los cambios en archivos.\nSe eligieron simulando los tres tipos de daltonismo. Debajo se ven los que se usan ahora.", "It changes the colors that are easy to mix up: the orange and cyan of the interface, errors, what is correct or in use, the memory bars and the changes to files.\nThey were chosen by simulating the three types of color blindness. Below are the ones in use now."),
        "sec_shortcuts" => s!("Accesos directos", "Shortcuts"),
        "short_desktop" => s!("Escritorio", "Desktop"),
        "short_desktop_hint" => s!("Un icono de Magma en el escritorio", "A Magma icon on the desktop"),
        "short_start" if cfg!(target_os = "linux") => s!("Menú de aplicaciones", "Applications menu"),
        "short_start_hint" if cfg!(target_os = "linux") => s!("Magma en la lista de aplicaciones y en su buscador, con su icono", "Magma in the list of applications and in its search, with its icon"),
        "short_start" => s!("Menú Inicio", "Start menu"),
        "short_start_hint" => s!("Magma en la lista de aplicaciones y en el buscador de Windows. Desde ahí puedes anclarlo.", "Magma in the list of apps and in Windows search. You can pin it from there."),
        "short_sign_in" if cfg!(target_os = "linux") => s!("Abrir Magma al iniciar sesión", "Open Magma when you sign in"),
        "short_sign_in" => s!("Abrir Magma al iniciar Windows", "Open Magma when Windows starts"),
        "short_sign_in_hint" => s!("Se queda en la bandeja, junto al reloj. Basalt no se inicia solo.", "It stays in the tray, next to the clock. Basalt does not start by itself."),
        "short_failed" => s!("No se pudo cambiar el acceso directo", "Could not change the shortcut"),
        "tab_launch" => s!("Arranque", "Launch"),
        "launch_memory" => s!("Memoria y contexto", "Memory and context"),
        "launch_model" => s!("Modelo", "Model"),
        "launch_server" => s!("Servidor", "Server"),
        "auto_long" => s!("Ajuste automático", "Automatic settings"),
        "mode_simple" => s!("Sencillo", "Simple"),
        "mode_detailed" => s!("Detallado", "Detailed"),
        "mode_simple_about" => s!("Para usar IA en tu equipo sin complicaciones. Magma elige los ajustes por ti.", "To use AI on your computer without complications. Magma chooses the settings for you."),
        "mode_detailed_about" => s!("Para quien quiere tener el control: la memoria, el contexto y el rendimiento, siempre a la vista.", "For those who want to be in control: memory, context and performance, always in sight."),
        "sec_window" => s!("En la ventana principal", "In the main window"),
        "sec_start" => s!("Al iniciar", "At startup"),
        "sec_state" => s!("Estado", "Status"),
        "sec_language" => s!("Idioma", "Language"),
        "lang_auto" => s!("Automático (sistema)", "Automatic (system)"),
        "sec_config" => s!("Fichero de configuración", "Settings file"),
        "open" => s!("Abrir", "Open"),
        "install_locked" => s!("Detén Basalt para cambiar la instalación.", "Stop Basalt to change the installation."),
        "about_app" => s!(
            "© 2026 Alejandro Gil Segura, licencia GPL-3.0. No oficial ni afiliada a Basalt.",
            "© 2026 Alejandro Gil Segura, GPL-3.0 license. Unofficial, not affiliated with Basalt."
        ),
        "about_basalt" => s!(
            "© 2026 Jesús Gulfo, licencia MIT. El nombre y el icono de Basalt le pertenecen.",
            "© 2026 Jesús Gulfo, MIT license. The Basalt name and icon belong to its author."
        ),
        // groups of options and extra arguments
        "group_memory" => s!("Memoria y expertos", "Memory and experts"),
        "group_conversation" => s!("Conversaciones", "Conversations"),
        "group_server" => s!("Servidor", "Server"),
        "group_gpu" => s!("Varias GPU", "Multiple GPUs"),
        "amount_all" => s!("todo", "all"),
        "amount_hint" => s!(
            "Escribe la cantidad exacta. En gris, la que usa Basalt por defecto: vuelve a ella borrando el texto o con doble clic en la barra.",
            "Type the exact amount. In grey, Basalt's default: go back to it by clearing the text or double-clicking the bar."
        ),
        "by_default" => s!("por defecto", "default"),
        "extra_args" => s!("Argumentos extra", "Extra arguments"),
        "extra_args_hint" => s!("Cualquier otra opción de Basalt, como se escribe en la consola", "Any other Basalt option, as typed in the console"),
        "extra_args_warning" => s!("Revisa los avisos antes de arrancar. Quita las opciones repetidas y comprueba que las demás existen en tu versión de Basalt.", "Check the warnings before starting. Remove duplicate options and check that your version of Basalt recognizes the others."),
        "set_color_blind_active" => s!("Ya estás usando la paleta adaptada. Las muestras de abajo indican los colores actuales. Desmarca la casilla para recuperar la paleta original.", "The adapted palette is active. The samples below show the current colors. Clear the checkbox to restore the original palette."),
        "set_instructions_empty" => s!("No hay instrucciones personalizadas. Puedes indicar, por ejemplo, en qué idioma prefieres las respuestas. También se enviarán en los chats de incógnito y ocuparán contexto.", "No custom instructions are set. You can specify a preferred reply language, for example. They will also be sent in incognito chats and use context."),
        "set_git_branch_current" => s!("Los nuevos repositorios que inicies desde el chat empezarán en «{}». Cambiar la selección no modifica repositorios existentes ni los ajustes de Git de tu equipo.", "New repositories you start from chat will begin on “{}”. Changing this selection leaves existing repositories and your computer’s Git settings untouched."),
        "extra_args_note" => s!(
            "Cualquier otra opción de Basalt, tal como se escribe en la consola. Comillas para las rutas con espacios. Se aplican al próximo inicio. Para la clave de API, usa la opción «Clave API».",
            "Any other Basalt option, as typed in the console. Use quotes for paths with spaces. Applied on next start. For the API key, use the “API key” setting."
        ),
        "extra_args_key" => s!("La clave de API está escrita en los argumentos extra.", "The API key is written in the extra arguments."),
        "extra_args_key_help" => s!(
            "La clave puede quedar visible en la configuración y en los argumentos del proceso. Usa la opción Clave API para indicar un archivo de texto con la clave en la primera línea. Protege también ese archivo.",
            "The key may be visible in the configuration and process arguments. Use the API key setting to select a text file with the key on its first line. Protect that file as well."
        ),
        "extra_repeated" => s!("Ya está en los ajustes; quítalo de un sitio", "Already in the settings; remove it from one place"),
        "exposed" => s!("Red local sin clave de API", "Local network, no API key"),
        "exposed_hint" => s!(
            "Sin clave de API, cualquiera de tu red puede usar Basalt. Pulsa para ponerla en los ajustes.",
            "Without an API key, anyone on your network can use Basalt. Click to set one in the settings."
        ),
        // memory
        "memory" => s!("Memoria", "Memory"),
        "server_data" => s!("Datos del servidor", "Server data"),
        "mem_loading" => s!("calculando…", "calculating…"),
        "mem_no_model" => s!(
            "Elige un modelo para ver cuánto ocupará.",
            "Choose a model to see how much it will take."
        ),
        "mem_no_gpu" => s!("No se ha podido leer la memoria de la GPU.", "Could not read the GPU memory."),
        "mem_several_gpus" => s!("Con varias GPU no se calcula.", "Not calculated with multiple GPUs."),
        "mem_ssd_hint" => s!("Expertos del modelo que no caben ni en la GPU ni en la RAM y se leen del SSD, sobre el total de expertos. Cuantos menos, más rápido. No es la capacidad del disco.", "Experts of the model that do not fit on the GPU or in RAM and are read from the SSD, out of all its experts. The fewer, the faster. It is not the capacity of the disk."),
        "mem_estimate" => s!("estimación", "estimate"),
        "mem_learned" => s!("estimación ajustada a tu equipo", "estimate adjusted to your computer"),
        "mem_live" => s!("en tiempo real", "live"),
        "mem_measured" => s!("según Basalt", "reported by Basalt"),
        "mem_others" => s!("Otros", "Others"),
        "mem_fixed" => s!("Fijo", "Fixed"),
        "mem_experts" => s!("Expertos", "Experts"),
        "mem_kv" => s!("Conversación", "Conversation"),
        "mem_free" => s!("Libre", "Free"),
        "mem_tight" => s!(
            "Los expertos caben muy justos: puede que alguno quede en el SSD.",
            "The experts barely fit: a few may stay on the SSD."
        ),
        "mem_hint" => s!("Fijo: lo que Basalt ocupa siempre. Expertos: las partes del modelo que se reparten entre la GPU (lo más rápido), la RAM y el SSD (lo más lento). Conversación: con el contexto lleno; en la GPU, mientras no se llena, ese sitio lo usan los expertos.", "Fixed: what Basalt always takes up. Experts: the parts of the model split between the GPU (fastest), RAM and the SSD (slowest). Conversation: with the context full; on the GPU, the experts use that space until it fills up."),
        "mem_ctx" => s!("En la VRAM solo caben unos {}K tokens", "Only about {}K tokens fit in VRAM"),
        "mem_ctx_help" => s!(
            "El contexto elegido no cabe entero en la GPU: al llegar a esa cantidad, Basalt no podrá seguir. Reduce el contexto, usa una caché KV más pequeña (nvfp4) o baja «KV en VRAM» a 32K para guardar el resto en la RAM, que es más lento.",
            "The chosen context does not fit on the GPU: once it reaches that size, Basalt cannot go on. Reduce the context, use a smaller KV cache (nvfp4), or lower \"KV in VRAM\" to 32K to keep the rest in RAM, which is slower."
        ),
        "mem_missing" => s!("El modelo no cabe en la VRAM: faltan {} GB", "The model does not fit in VRAM: {} GB short"),
        "mem_missing_help" => s!(
            "La parte del modelo que tiene que estar siempre en la GPU ya es mayor que la memoria libre. Cierra programas que usen la GPU, baja la reserva de VRAM o elige un modelo más pequeño.",
            "The part of the model that must always be on the GPU is already bigger than the free memory. Close programs that use the GPU, lower the VRAM reserve or choose a smaller model."
        ),
        "mem_no_ram" => s!("El modelo no cabe en la RAM: faltan {} GB", "The model does not fit in RAM: {} GB short"),
        "mem_no_ram_help" => s!(
            "Este modelo no puede leer del SSD lo que no cabe en la memoria, y Basalt no arrancaría. Cierra programas, baja el contexto o elige otro modelo.",
            "This model cannot read from the SSD what does not fit in memory, and Basalt would not start. Close programs, lower the context or choose another model."
        ),
        "mem_ram_short" => s!("La RAM va muy justa", "RAM is very tight"),
        "mem_ram_short_help" => s!(
            "Arranca, pero si otro programa necesita memoria, Basalt cortará las respuestas. Cierra programas, baja el contexto o elige otro modelo.",
            "It starts, but if another program needs memory, Basalt will cut its replies short. Close programs, lower the context or choose another model."
        ),
        "mem_kv_needless" => s!("La conversación cabe entera en la VRAM", "The whole conversation fits in VRAM"),
        "mem_kv_needless_help" => s!(
            "Ahora parte de ella va a la RAM y eso la hace más lenta: en las pruebas, entre un 20 y un 35 %. Pon «KV en VRAM» en «todo» (doble clic en la barra) o pulsa «Ajuste automático».",
            "Part of it now goes to RAM, which is slower: 20 to 35 % in our measurements. Set \"KV in VRAM\" to \"all\" (double-click the bar) or press \"Automatic settings\"."
        ),
        "mem_kv_unknown" => s!("Falta saber cuánto ocupa la conversación", "The size of the conversation is not known yet"),
        "mem_kv_unknown_help" => s!(
            "Basalt no documenta cuánto ocupa la conversación en este modelo. La app lo sabrá tras el primer inicio y ajustará las barras.",
            "Basalt does not document how much memory the conversation takes with this model. The app will know after the first start and adjust the bars."
        ),
        // models to download
        "models_open" => s!("Descargar modelos…", "Download models…"),
        "models_title" => s!("Modelos", "Models"),
        "models_help_all" => s!("Ves todos los modelos, incluidos los que superan la memoria disponible.", "You see all models, including those that exceed available memory."),
        "models_help_filtered" => s!("Se ocultan los que no caben salvo los locales, el elegido y las descargas en curso.", "Models that do not fit are hidden unless local, selected or downloading."),
        "models_help" => s!(
            "El ajuste depende de la memoria libre y de tu configuración. Pulsa un nombre para ver la licencia en Hugging Face.\n\
            • Encaja: cabe en la GPU y la RAM.\n\
            • Justo: puede necesitar el SSD o un contexto menor.\n\
            • No cabe: falta memoria o habría que leer demasiado del disco.\n\
            • MoE: solo parte de los parámetros trabaja en cada token. B indica miles de millones.\n\
            • Denso: todos los parámetros trabajan en cada token.\n\
            • Comunidad: lo publica un tercero y lo enlaza la documentación de Basalt.\n\
            Puedes pausar y reanudar las descargas. Magma verifica cada archivo al terminar.",
            "Fit depends on free memory and your settings. Select a name to see its license on Hugging Face.\n\
            • Fits: fits in GPU and system memory.\n\
            • Tight: may need SSD reads or a shorter context.\n\
            • Too big: too little memory or too much data would need to come from disk.\n\
            • MoE: only some parameters work on each token. B stands for billions.\n\
            • Dense: all parameters work on every token.\n\
            • Community: published by a third party and linked from Basalt’s documentation.\n\
            You can pause and resume downloads. Magma verifies each file when it finishes."
        ),
        "models_community" => s!("comunidad", "community"),
        "models_loading" => s!("Buscando modelos en Hugging Face…", "Looking for models on Hugging Face…"),
        "models_error" => s!("No se pudo leer la lista de modelos", "Could not read the list of models"),
        "models_none" => s!("Ningún modelo cabe en este equipo.", "No model fits on this computer."),
        "models_retry" => s!("Reintentar", "Try again"),
        "models_unknown_pc" => s!("No se ha podido leer la memoria del equipo", "Could not read the computer's memory"),
        "models_free" => s!("libres", "free"),
        "models_fits" => s!("Encaja", "Fits"),
        "models_tight" => s!("Justo", "Tight"),
        "models_no" => s!("No cabe", "Too big"),
        "models_why_gpu" => s!("Entero en la GPU", "All of it on the GPU"),
        "models_why_gpu_rest" => s!("En la GPU", "On the GPU"),
        "models_why_table" => s!("; aparte, una tabla de {} en el SSD", "; plus a {} table on the SSD"),
        "models_why_ram" => s!("Entre la GPU y la RAM", "Split between the GPU and RAM"),
        "models_why_tight" => s!("Entre la GPU y la RAM, muy justo", "Split between the GPU and RAM, barely"),
        "models_why_ssd" => s!("Unos {} GB se leerían del SSD", "About {} GB would be read from the SSD"),
        "models_why_context" => s!("Con un contexto de hasta {}K", "With a context of up to {}K"),
        "models_why_no_ram" => s!("Faltan {} GB de RAM", "{} GB more RAM needed"),
        "models_why_vram" => s!("Faltan {} GB de VRAM", "{} GB more VRAM needed"),
        "models_page" => s!("Ver su página en Hugging Face", "View on Hugging Face"),
        "models_folder" => s!("Carpeta…", "Folder…"),
        "models_show_all" => s!("Ver también los que no caben", "Also show the ones that do not fit"),
        "models_download" => s!("Descargar", "Download"),
        "models_resume" => s!("Reanudar", "Resume"),
        "models_pause" => s!("Pausar", "Pause"),
        "models_delete" => s!("Borrar", "Delete"),
        "models_delete_hint" => s!("Borrar del disco", "Delete from disk"),
        "models_delete_stop" => s!("Basalt lo está usando: detenlo antes de borrarlo", "Basalt is using it: stop it before deleting it"),
        "models_delete_ask_selected" => s!("¿Borrar el modelo elegido? Se liberan {}.", "Delete the selected model? It frees {}."),
        "models_delete_next" => s!("Quedará elegido {}.", "{} will be selected."),
        "models_delete_last" => s!("No quedará ninguno.", "None will be left."),
        "models_none_selected" => s!("No hay ningún modelo elegido: usa uno de la lista o descárgalo para poder iniciar Basalt.", "No model is selected: use one from the list, or download one, to start Basalt."),
        "models_delete_ask" => s!("¿Borrar del disco? Se liberan {}", "Delete from disk? It frees {}"),
        "models_delete_failed" => s!("No se pudo borrar", "Could not delete"),
        "models_keep" => s!("Conservar", "Keep"),
        "models_use" => s!("Usar", "Use"),
        "models_use_hint" => s!(
            "Pasa a ser el modelo de Basalt. Los ajustes que no valgan para él vuelven a su valor por defecto; los del modelo actual se guardan para cuando vuelvas a usarlo.",
            "It becomes Basalt's model. Settings that do not suit it go back to their default; those of the current model are kept for when you use it again."
        ),
        "models_use_wait" => s!("Espera a que Basalt termine de arrancar, de detenerse o el test", "Wait for Basalt to finish starting, stopping or testing"),
        "models_switch" => s!("Cambiar", "Change"),
        "models_switch_ask" => s!("Basalt se reiniciará con él. Si está respondiendo, la respuesta se cortará.", "Basalt will restart with it. If it is answering, the reply will be cut short."),
        "first_title" => s!("Primera vez con {}", "First time with {}"),
        "retest_title" => s!("Test con Basalt {}", "Test with Basalt {}"),
        "retest_last" => s!(
            "El último test de {model} se hizo con Basalt {version}.",
            "The last test of {model} used Basalt {version}."
        ),
        "retest_model" => s!(
            "No hay un test guardado de {model} para esta versión.",
            "There’s no saved test for {model} with this version."
        ),
        "retest_text" => s!(
            "Otros ajustes podrían ir mejor ahora. Te recomendamos hacer el test. Tarda unos 5 minutos y puedes cancelarlo. Si eliges «Iniciar sin test», no volveremos a preguntarte por este modelo con esta versión.",
            "Other settings may be faster now. We recommend running the test. It takes about 5 minutes and you can cancel it. If you choose “Start without it”, we won’t ask again for this model with this version."
        ),
        "first_text" => s!(
            "Antes de iniciarlo puedes hacer un test: prueba varias combinaciones de ajustes en este equipo y recomienda la más rápida. Tarda unos 5 minutos y se puede cancelar.",
            "Before starting it you can run a test: it tries several combinations of settings on this computer and recommends the fastest one. It takes about 5 minutes, and you can cancel it."
        ),
        "first_close_apps" => s!(
            "Cierra las aplicaciones que no vayas a usar mientras tengas Basalt abierto: cuanta más memoria libre haya, mejor irá el modelo.",
            "Close the apps you will not use while Basalt is open: the more free memory there is, the better the model runs."
        ),
        "first_ram" => s!("RAM libre ahora: {free} de {total} GB", "Free RAM now: {free} of {total} GB"),
        "first_restart" => s!("Basalt se reiniciará. Si está respondiendo, la respuesta se cortará.", "Basalt will restart. If it is answering, the reply will be cut short."),
        "first_test" => s!("Hacer el test", "Run the test"),
        "first_start" => s!("Iniciar sin test", "Start without it"),
        "switch_title" => s!("¿Cambiar de modelo?", "Change the model?"),
        "switch_text" => s!("Basalt se reiniciará con {}. Si está respondiendo, la respuesta se cortará.", "Basalt will restart with {}. If it is answering, the reply will be cut short."),
        "models_in_use" => s!("En uso", "In use"),
        "models_selected" => s!("Elegido", "Selected"),
        "models_moe" => s!("MoE", "MoE"),
        "models_dense" => s!("Denso", "Dense"),
        "models_active" => s!("{a} activos de {b}", "{a} active of {b}"),
        "models_total" => s!("{b} parámetros", "{b} parameters"),
        "models_one" => s!("Se descarga uno a la vez", "One download at a time"),
        "models_checking" => s!("Comprobando lo descargado…", "Verifying the download…"),
        "connecting" => s!("Conectando…", "Connecting…"),
        "models_of" => s!("{a} de {b}", "{a} of {b}"),
        "models_paused" => s!("en pausa", "paused"),
        "models_different" => s!("En la carpeta hay otra versión de este fichero; se sustituirá", "The folder has a different version of this file; it will be replaced"),
        "models_no_space" => s!("Faltan {} libres en el disco", "{} more free disk space needed"),
        "models_failed" => s!("No se pudo descargar", "Could not download"),
        // versions of Basalt
        "ver_open" => s!("Versiones y actualizaciones…", "Versions and updates…"),
        "ver_open_hint" => s!("Busca versiones nuevas de Magma y de Basalt", "Looks for new versions of Magma and Basalt"),
        "ver_title" => s!("Versiones y actualizaciones", "Versions and updates"),
        "ver_help_auto" => s!("Al actualizar Magma, la aplicación se reinicia y Basalt sigue en marcha.", "Updating Magma restarts the app and leaves Basalt running."),
        "ver_help_manual" => s!("Esta copia de Magma se actualiza manualmente. Las versiones de Basalt se gestionan aquí.", "Update this copy of Magma manually. Manage Basalt versions here."),
        "ver_help" => s!(
            "Las versiones de Basalt se instalan en carpetas separadas y comparten Python y CUDA en la carpeta env.\n\
            • Instalar: descarga y comprueba la versión sin cambiar la que usas. Puedes hacerlo con Basalt en marcha.\n\
            • Usar: cambia de versión y conserva los ajustes. Si Basalt está en marcha, se reinicia.\n\
            «Compatibilidad sin comprobar» significa que Magma aún no sabe qué ajustes admite esa versión.\n\
            • Borrar: elimina solo esa versión; con la última se van también el Python y CUDA de env. La versión elegida y las carpetas con modelos están protegidas.",
            "Basalt versions live in separate folders and share Python and CUDA in the env folder.\n\
            • Install: download and check a version without switching. You can do this while Basalt runs.\n\
            • Use: switch versions and keep your settings. Basalt restarts if running.\n\
            “Compatibility not checked” means Magma doesn't yet know which settings that version supports.\n\
            • Delete: remove only that version; the last one also takes the Python and CUDA in env. The selected version and folders containing models are protected."
        ),
        "ver_installing" => s!("Instalando Basalt", "Installing Basalt"),
        "ver_installing_short" => s!("Instalando", "Installing"),
        "ver_new" => s!("nueva", "new"),
        "ver_date" => s!("Publicada el", "Published on"),
        "ver_page" => s!("Ver su página en GitHub", "View on GitHub"),
        "ver_install" => s!("Instalar", "Install"),
        "ver_current" => s!("Elegida", "Selected"),
        "ver_use_hint" => s!("Pasa a ser la versión de Basalt, con los mismos ajustes", "It becomes your Basalt version, with the same settings"),
        "ver_switch_ask" => s!("Basalt se reiniciará con ella. Si está respondiendo, la respuesta se cortará.", "Basalt will restart with it. If it is answering, the reply will be cut short."),
        "ver_delete_ask_last" => s!("¿Borrar del disco, con el Python y CUDA de la carpeta env? Se liberan {}", "Delete from disk, along with the Python and CUDA in the env folder? It frees {}"),
        "ver_delete_ask_venv" => s!("¿Borrar del disco, con el Python que tiene dentro? Se liberan {}", "Delete from disk, along with the Python inside it? It frees {}"),
        "ver_lost" => s!("No admite ajustes que usas", "It does not support some settings you use"),
        "ver_unchecked" => s!("Compatibilidad sin comprobar", "Compatibility not checked"),
        "ver_not_ready" => s!("Está en la carpeta, pero le falta el Python o CUDA que necesita", "It is in the folder, but the Python or CUDA it needs is missing"),
        "ver_needs" => s!("Se descargan como mucho:", "Download, at most:"),
        "ver_unpack" => s!("Descomprimiendo…", "Unpacking…"),
        "ver_msvc" => s!("Descargando el runtime de Visual C++…", "Downloading the Visual C++ runtime…"),
        "ver_python" => s!("Preparando su Python…", "Preparing its Python…"),
        "ver_check" => s!("Comprobando que arranca…", "Checking that it starts…"),
        "ver_failed" => s!("No se pudo instalar", "Could not install"),
        "ver_no_start" => s!("Descargada, pero no arranca en este equipo", "Downloaded, but it does not start on this computer"),
        "ver_belongings" => s!("No se borra: tiene dentro algo tuyo", "Not deleted: it has files of yours inside"),
        "ver_show_all" => s!("Ver también las antiguas", "Also show older ones"),
        "ver_notes" => s!("Novedades de {}", "What's new in {}"),
        "ver_upgrading" => s!("Cambios al actualizar", "Changes when updating"),
        "ver_issues" => s!("Problemas conocidos", "Known issues"),
        "ver_highlights" => s!("Lo más destacado", "Highlights"),
        "ver_good_to_know" => s!("Conviene saber", "Good to know"),
        "ver_all_notes" => s!("Ver todos los cambios en GitHub", "See all changes on GitHub"),
        // first installation
        "setup_title" => s!("Instalar Basalt", "Install Basalt"),
        "setup_go_on" => s!("Seguir con la instalación", "Continue the installation"),
        "setup_see" => s!("Pulsa para ver cómo va", "Click to see the progress"),
        "sec_setup" => s!("Instalación inicial", "First installation"),
        "setup_open" => s!("Abrir asistente…", "Open setup…"),
        "setup_open_hint" => s!("Instala Basalt y un modelo paso a paso", "Installs Basalt and a model step by step"),
        "setup_help_model" => s!("Magma recomienda un modelo según la memoria disponible. Compara el espacio de descarga y la memoria necesaria antes de elegir. Podrás añadir otros modelos después.", "Magma recommends a model based on available memory. Compare download size and memory requirements before choosing. You can add other models later."),
        "setup_help_mode" => s!("El modo sencillo muestra los controles principales. El detallado permite ajustar la memoria y los parámetros de arranque. Puedes cambiar de modo en Ajustes → Aplicación.", "Simple mode shows the main controls. Detailed mode lets you tune memory and launch settings. Switch modes later in Settings → Application."),
        "setup_help_shortcuts" => s!("Marca solo los accesos que quieras crear al terminar la instalación. Si dejas todas las casillas vacías, podrás seguir abriendo Magma desde su carpeta.", "Select the shortcuts to create when setup finishes. If you leave them all unchecked, you can still open Magma from its folder."),
        "setup_help_install" => s!("Magma prepara las dependencias, comprueba los archivos y prueba el arranque con el modelo elegido. Puedes pausar o cerrar y continuar más tarde. Cancelar elimina las descargas de la instalación.", "Magma prepares dependencies, checks files and tests startup with the selected model. Pause or close to resume later. Cancelling removes setup downloads."),
        "setup_help" => s!("Elige una carpeta donde puedas escribir y con espacio para Basalt y los modelos. Magma descarga Basalt de GitHub, prepara Python y obtiene las bibliotecas de CUDA de NVIDIA en PyPI. No necesitas permisos de administrador.", "Choose a writable folder with room for Basalt and the models. Magma downloads Basalt from GitHub, prepares Python and gets NVIDIA’s CUDA libraries from PyPI. You do not need administrator rights."),
        "setup_1" => s!("Paso 1 de 5: qué tiene este equipo y dónde se instala", "Step 1 of 5: what this computer has and where to install"),
        "setup_2" => s!("Paso 2 de 5: con qué modelo empezar", "Step 2 of 5: which model to start with"),
        "setup_3" => s!("Paso 3 de 5: cómo quieres usar Magma", "Step 3 of 5: how you want to use Magma"),
        "setup_4" => s!("Paso 4 de 5: cómo quieres abrir Magma", "Step 4 of 5: how you want to open Magma"),
        "setup_mode_later" => s!("Puedes cambiarlo cuando quieras en Ajustes → Aplicación.", "You can change it at any time in Settings → Application."),
        "setup_going" => s!("Paso 5 de 5: puedes cerrar esta ventana, sigue en segundo plano", "Step 5 of 5: you can close this window, it continues in the background"),
        "setup_stopped" => s!("Está a medias: sigue donde se quedó", "Half done: it continues where it left off"),
        "setup_failed" => s!("No ha podido terminar. Lo que ya está hecho no se repite.", "It could not finish. What is already done will not be repeated."),
        "setup_done" => s!("Listo: Basalt está en marcha. El test mide qué ajustes van más rápido aquí; tarda unos minutos.", "Done: Basalt is running. The test measures which settings are fastest here; it takes a few minutes."),
        "setup_computer" => s!("Este equipo", "This computer"),
        "setup_gpu" => s!("Tarjeta", "Graphics card"),
        "setup_driver" => s!("Driver", "Driver"),
        "setup_system" => s!("Sistema", "System"),
        "setup_cpu" => s!("Procesador", "Processor"),
        "setup_ram" => s!("RAM", "RAM"),
        "setup_no_gpu" => s!("No se encuentra ninguna tarjeta NVIDIA. Si tienes una, instala su driver y vuelve a abrir esta ventana.", "No NVIDIA card was found. If you have one, install its driver and open this window again."),
        "setup_old_gpu" => s!("Basalt solo funciona con tarjetas Blackwell: la serie RTX 50 y las profesionales de su generación.", "Basalt only works with Blackwell cards: the RTX 50 series and the professional cards of that generation."),
        "setup_ada_gpu" => s!(
            "Basalt solo funciona con tarjetas Blackwell (serie RTX 50). Para la tuya, una Ada (serie RTX 40), hay una versión no oficial, Basalt-Ada, que Magma todavía no instala.",
            "Basalt only works with Blackwell cards (RTX 50 series). For yours, an Ada card (RTX 40 series), there is an unofficial version, Basalt-Ada, which Magma cannot install yet."
        ),
        "setup_see_ada" => s!("Ver la página de Basalt-Ada", "View the Basalt-Ada page"),
        "setup_old_driver" => s!("Basalt necesita el driver 580 o uno posterior.", "Basalt needs driver 580 or later."),
        "setup_old_driver_linux" => s!(
            "Basalt necesita el driver 580.95.05 o uno posterior. Actualízalo con los paquetes de tu distribución.",
            "Basalt needs driver 580.95.05 or later. Update it with the packages of your distribution."
        ),
        "setup_loop_driver" => s!(
            "Con los drivers 615 anteriores al 615.71.09, Basalt repite la respuesta sin fin. Actualízalo con los paquetes de tu distribución.",
            "With the 615 drivers before 615.71.09, Basalt repeats its reply without end. Update it with the packages of your distribution."
        ),
        "setup_old_linux" => s!(
            "Basalt necesita un Linux con glibc 2.38 o posterior, como Ubuntu 24.04 o Debian 13.",
            "Basalt needs a Linux with glibc 2.38 or later, such as Ubuntu 24.04 or Debian 13."
        ),
        "setup_old_windows" => s!("Basalt necesita Windows 10 1903 o posterior.", "Basalt needs Windows 10 1903 or later."),
        "setup_no_avx2" => s!("Basalt necesita un procesador con AVX2.", "Basalt needs a processor with AVX2."),
        "setup_get_driver" => s!("Descargar el driver de la página de NVIDIA", "Download the driver from NVIDIA's website"),
        "setup_folder" => s!("Carpeta", "Folder"),
        "setup_folder_hint" => s!("Ahí quedará todo: Basalt, su Python, CUDA, los modelos y los logs.", "Everything goes there: Basalt, its Python, CUDA, the models and the logs."),
        "setup_folder_bad" => s!("No se puede escribir en esa carpeta", "Cannot write to that folder"),
        "setup_here" => s!("Ya tiene Basalt {}: se usará.", "It already has Basalt {}: it will be used."),
        "setup_have" => s!("Ya lo tengo…", "I already have it…"),
        "setup_next" => s!("Siguiente", "Next"),
        "setup_back" => s!("Atrás", "Back"),
        "setup_resume" => s!("Seguir", "Continue"),
        "setup_undo" => s!("Cancelar…", "Cancel…"),
        "setup_undo_yes" => s!("Cancelar y borrar", "Cancel and delete"),
        "setup_undo_all" => s!(
            "¿Cancelar la instalación? Se borra lo que ha descargado ({}): Basalt, Python, CUDA y el modelo. Lo demás de la carpeta se queda.",
            "Cancel the installation? What it has downloaded ({}) will be deleted: Basalt, Python, CUDA and the model. Everything else in the folder stays."
        ),
        "setup_undo_model" => s!(
            "¿Cancelar la instalación? Se borra lo que ha descargado del modelo ({}). El Basalt que ya tenías se queda.",
            "Cancel the installation? What it has downloaded of the model ({}) will be deleted. The Basalt you already had stays."
        ),
        "setup_undoing" => s!("Cancelando y borrando lo descargado…", "Canceling and deleting the downloads…"),
        "setup_best" => s!("recomendado", "recommended"),
        "setup_have_it" => s!("ya descargado", "already downloaded"),
        "setup_half" => s!("a medias", "half downloaded"),
        "setup_all" => s!("Ver todos los que caben", "Show all that fit"),
        "setup_licence" => s!("Página y licencia de {}", "Page and license of {}"),
        "setup_basalt_all" => s!("Basalt, Python y CUDA", "Basalt, Python and CUDA"),
        "setup_the_model" => s!("Modelo", "Model"),
        "setup_disk" => s!("Libre en el disco", "Free disk space"),
        "setup_commit" => s!(
            "Con este modelo, a Windows podrían faltarle unos {} GB de memoria virtual y Basalt podría cerrarse. Si pasa, aumenta el archivo de paginación (Sistema → Configuración avanzada → Rendimiento).",
            "With this model, Windows could be about {} GB of virtual memory short and Basalt could close. If it happens, make the page file larger (System → Advanced settings → Performance)."
        ),
        "setup_go" => s!("Descargar e instalar", "Download and install"),
        "setup_go_local" => s!("Preparar e iniciar", "Prepare and start"),
        "setup_no_network" => s!("No se pudo consultar por Internet", "Could not connect to the Internet"),
        "setup_stop_first" => s!("Detén Basalt antes de seguir.", "Stop Basalt before continuing."),
        "setup_python" => s!("Python y CUDA", "Python and CUDA"),
        "setup_settings" => s!("Ajustes", "Settings"),
        "setup_kv" => s!("KV", "KV"),
        "setup_port" => s!("puerto", "port"),
        "setup_start" => s!("Arranque de prueba", "Trial start"),
        "setup_test" => s!("Hacer el test", "Run the test"),
        // updates of the app
        "upd_at_start" => s!("Buscar actualizaciones de Magma y Basalt", "Check for Magma and Basalt updates"),
        "upd_to_date" => s!("Al día", "Up to date"),
        "upd_new" => s!("Nueva:", "New:"),
        "upd_latest" => s!("Tienes la última versión.", "You have the latest version."),
        "upd_check_failed" => s!("No se pudo comprobar", "Could not check for updates"),
        "upd_available" => s!("Disponible:", "Available:"),
        "upd_click_see" => s!("Pulsa para ver qué hay de nuevo e instalarlo", "Click to see what's new and install it"),
        "upd_downloading" => s!("Descargando", "Downloading"),
        "upd_failed" => s!("No se pudo actualizar", "Could not update"),
        "upd_ready" => s!("Descargada la versión", "Downloaded version"),
        "upd_ready_hint" => s!("al actualizar, se reinicia; Basalt no se detiene", "updating restarts Magma; Basalt keeps running"),
        "upd_restart_short" => s!("Actualizar", "Update"),
        "upd_you_have" => s!("Tienes la {}", "You have {}"),
        "upd_restart_hint" => s!("Pulsa para reiniciar la app con ella; si Basalt está en marcha, sigue en marcha", "Click to restart the app with it; if Basalt is running, it keeps running"),
        "upd_wait" => s!(
            "Se puede instalar cuando Basalt termine de arrancar, de detenerse o el test",
            "It can be installed once Basalt finishes starting, stopping or testing"
        ),
        "upd_download" => s!("Descargar", "Download"),
        _ => "?",
    }
}
