# Resource Monitor

Widget de escritorio para Windows que muestra el uso de CPU, RAM, GPU, red y disco en tiempo real. Escrito en Rust.

![El widget en tema oscuro, en tema claro y en modo compacto](docs/widget.png)

## Características

- **CPU, RAM, GPU, red y disco**, con gráficas del último minuto (a una lectura por segundo).
- **GPU NVIDIA** con temperatura, consumo y ventilador. En AMD e Intel, uso y memoria.
- **Modo compacto** con doble clic.
- **Se pega** a los bordes y esquinas de la pantalla, y se queda anclado al cambiar de tamaño.
- **Alertas** en rojo al superar los límites de uso o temperatura.
- **Personalizable:** métricas y su orden, tema, tamaño, opacidad, intervalo, adaptador de red y unidades.
- **Icono en la bandeja**, inicio con Windows y opción de dejar pasar los clics, útil mientras juegas.

## Instalación

Requiere Windows 10 u 11 de 64 bits. No necesita permisos de administrador.

Descarga el instalador de la [última versión](https://github.com/YoshiLoL0526/resource-monitor/releases/latest) y ábrelo. También puedes [compilarlo](#compilar).

El instalador no está firmado, así que Windows puede mostrar un aviso de SmartScreen: **Más información → Ejecutar de todas formas**.

## Uso

| Acción | Resultado |
|---|---|
| Arrastrar | Mueve el widget; cerca de un borde, se pega |
| Doble clic | Cambia entre modo normal y compacto |
| Clic derecho | Abre el menú |
| Clic en el icono de la bandeja | Muestra u oculta el widget |

### Temperatura de la CPU

Windows no ofrece este dato sin un driver de kernel, así que el widget lo lee de [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) si está abierto. Para activarlo, en ese programa: **Options → Remote Web Server → Run**.

## Configuración

Casi todo se cambia en la ventana de ajustes. También puedes editar `%APPDATA%\resource-monitor\config.toml`, que está comentado y se recarga solo al guardarlo.

Al guardar desde los ajustes solo se modifican las claves que cambian, así que tus comentarios se conservan.

## Compilar

Necesitas [Rust](https://rustup.rs) 1.96 o posterior con las herramientas de MSVC.

```powershell
cargo run --release    # compilar y abrir
cargo test             # pruebas
```

Para generar el instalador hace falta además [Inno Setup 6](https://jrsoftware.org/isinfo.php):

```powershell
winget install JRSoftware.InnoSetup
pwsh installer\build.ps1
```

El resultado queda en `target\installer`.

## Estructura

| Ruta | Contenido |
|---|---|
| `src/collector/` | Lectura de datos en un hilo propio, con un módulo por fuente |
| `src/widget.rs`, `src/look.rs` | Dibujo del widget, colores y escala |
| `src/app.rs` | Ventana, bandeja, ajustes y recarga de la configuración |
| `src/settings.rs` | Ventana de ajustes |
| `src/config.rs` | `config.toml` y estado guardado |
| `src/win.rs` | Llamadas a Win32 |
| `installer/` | Instalador |

## Limitaciones

- Con varias GPU solo se muestra una: la primera NVIDIA o, si no hay, la que tenga más memoria.
- El soporte de AMD e Intel usa los contadores de Windows y no se ha probado aún con tarjetas reales de esas marcas.

## Licencia

[MIT](LICENSE)
