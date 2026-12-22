-- letocons: monitor de consumo de medidores (TUI estilo btop).
-- Instalado por scripts/install.sh; se carga desde ~/.config/hypr/hyprland.lua
-- con: require("hypr.letocons")

-- Ventana flotante con blur y opacidad para la terminal que ejecuta letocons.
-- foot --app-id=letocons fija la clase de ventana "letocons".
o.window("^letocons$", {
    float = true,
    size = "1500 920",
    center = true,
    rounding = 8,
    border_size = 2,
    no_blur = false,
    opacity = "0.94 0.90",
})

-- SUPER + ALT + L abre letocons en una ventana foot flotante.
o.bind("SUPER + ALT + L", "letocons: consumo de medidores", "foot --app-id=letocons -T letocons -e letocons")
