<div align="center">
  <img src="assets/smash-sync.png" width="124" alt="Icono de Smash Sync">
  <h1>Smash Sync</h1>
  <p>Sincroniza tus mods de Super Smash Bros. Ultimate desde Windows a tu Switch por USB o microSD.</p>
  <p><strong>Windows x64</strong> · Rust · Interfaz en español · MTP experimental</p>
  <p><a href="https://github.com/miguelfdz/smash-sync/releases/latest/download/SmashSync.exe"><strong>Descargar Smash Sync para Windows x64</strong></a></p>
  <a href="https://github.com/miguelfdz/smash-sync/releases/latest">Notas de la versión y SHA-256</a> · <a href="docs/GUIA.md">Guía de uso</a> · <a href="#compilar-en-windows">Compilar</a>
</div>

![Plan de sincronización con un mod nuevo, uno actualizado y otro para retirar](docs/images/plan.png)

**La biblioteca de la PC es el origen.** Smash Sync compara las dos carpetas `ultimate/mods` y te muestra qué cambiaría en el Switch antes de escribir. Si cambias un traje, se envía la carpeta completa de ese mod. Los demás mods se quedan en su sitio.

> [!IMPORTANT]
> Los mods que solo estén en el Switch se apartarán de la biblioteca activa al aplicar el plan. Guarda en la PC lo que quieras conservar. Mantén cerrados el juego y MOSAIC durante la sincronización.

## Primeros pasos

1. [Descarga SmashSync.exe](https://github.com/miguelfdz/smash-sync/releases/latest/download/SmashSync.exe) y ábrelo. No necesitas instalar Rust ni Python. Si prefieres compilarlo, sigue las [instrucciones para Windows](#compilar-en-windows).
2. En **Ajustes** elige la carpeta local que contiene tus mods. Puedes configurar una carpeta para respaldos y un acceso directo a MOSAIC.
3. Para USB, inicia el servidor MTP en tu Switch, conecta el cable y pulsa **Switch por MTP**. Comprueba que aparezca la microSD. Si falta la carpeta de mods, pulsa **Crear ultimate/mods** para preparar la tarjeta sin copiar mods. Para una tarjeta conectada a la PC, configura la letra y la etiqueta de volumen.
4. Compara las bibliotecas. En **Plan listo**, revisa las altas, actualizaciones y retiradas antes de pulsar **Transferir a la Switch** o **Transferir a la microSD**. Puedes salir después del análisis sin escribir en el Switch.
5. Elige si quieres un respaldo completo en la PC y pulsa **Confirmar transferencia**. Mantén el dispositivo conectado hasta que finalice la operación.

| Cuándo usarlo | Control | Qué comprueba |
| --- | --- | --- |
| Primera conexión MTP o cambios externos en la tarjeta | **Verificar todo** | Estructura y SHA-256 de cada archivo. Guarda una referencia local. |
| Actualizaciones habituales por USB | **Análisis rápido** | Lista de carpetas, referencia local y contenido de los mods afectados o desconocidos. |
| microSD conectada directamente | **Analizar cambios** | Biblioteca local y archivos de la tarjeta. |

El modo rápido puede pasar por alto cambios externos dentro de una carpeta conocida. Para confirmar que todos los archivos coinciden, usa **Verificar todo**.

## Configuración y confirmación

| Selecciona tus carpetas | Revisa el plan y el respaldo |
| --- | --- |
| [![Ajustes de las rutas y la tarjeta](docs/images/ajustes.png)](docs/images/ajustes.png) | [![Confirmación de cambios y activación en ARCropolis](docs/images/confirmar.png)](docs/images/confirmar.png) |

Las tres capturas muestran la interfaz con datos de demostración y un destino MTP simulado.

- **Respaldos.** Las versiones anteriores se apartan en la tarjeta. La copia opcional en la PC protege también ante la pérdida de la tarjeta.
- **ARCropolis.** Puedes activar los mods nuevos en el perfil actual sin reactivar los anteriores. La opción requiere una cuenta identificable y un perfil compatible. La activación automática aún requiere validación en consola.
- **Registro.** Consulta el progreso, filtra los cambios y abre **Detalles MTP** para ver identificadores y huellas. Revisa las rutas personales antes de compartir un registro.

## Si se interrumpe el USB

**Carga interrumpida.** Espera a que la aplicación se detenga, reconecta el dispositivo y usa **Recuperar plan**. Al reanudar, se comprueban los archivos temporales y se omiten los que ya coinciden.

**Verificación pendiente.** Los cambios ya se aplicaron. Reinicia el servidor MTP y pulsa **Análisis rápido** para comprobar las carpetas afectadas. Evita repetir la transferencia.

MTP requiere que Windows pueda leer, crear, renombrar y mover carpetas en el almacenamiento del Switch. Si el servidor no permite estas operaciones, utiliza la microSD directamente. Consulta la [guía de recuperación y respaldos](docs/GUIA.md#reanudar-una-carga-mtp).

## Compilar en Windows

Instala Rust estable con rustup, las herramientas de compilación C++ de Visual Studio y el SDK de Windows. Desde PowerShell, en la carpeta del repositorio, ejecuta

```powershell
cargo test --locked --release
cargo build --locked --release
.\target\release\SmashSync.exe
```

La versión de consola se llama `smash-sync.exe`. Estos ejemplos solo consultan el dispositivo.

```powershell
.\target\release\smash-sync.exe --detect
.\target\release\smash-sync.exe --source "D:\MOSAIC\ultimate\mods" --mtp --dry-run
.\target\release\smash-sync.exe --source "D:\MOSAIC\ultimate\mods" --sd E: --label SWITCH --dry-run
```

## Créditos

Proyecto independiente de [miguelfdz](https://github.com/miguelfdz). Usa egui/eframe y una adaptación de [mtp-windows](https://github.com/quinnjr/mtp-windows) para Windows Portable Devices. Las licencias de esa dependencia están en [vendor/mtp-windows](vendor/mtp-windows). El repositorio no incluye juegos, mods ni archivos de Nintendo.
