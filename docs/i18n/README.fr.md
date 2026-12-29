# EncoreCast

[English](../../README.md) · [繁體中文](README.zh-TW.md) · [简体中文](README.zh-CN.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Deutsch](README.de.md) · **Français** · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [Italiano](README.it.md)

**Offrez un rappel à votre ancienne enceinte réseau.** EncoreCast envoie le son de votre PC Windows vers une enceinte DLNA, en Wi-Fi.

> En développement (0.3.0), testé sur un seul modèle d'enceinte pour l'instant. Le panneau et les messages en ligne de commande existent en anglais et en chinois traditionnel ; les guides liés, pour l'instant, uniquement en chinois traditionnel.

## Pourquoi l'utiliser

- **Enceinte introuvable ?** Ajoutez-la par son adresse IP.
- **Connectée, mais muette ?** EncoreCast essaie plusieurs formats et n'annonce un succès que si le temps de lecture de l'enceinte avance vraiment.
- **Vous ne savez pas d'où vient le problème ?** `encorecast doctor` vérifie chaque étape et propose une solution, sans modifier vos réglages.
- **Connexion perdue ?** Elle est rétablie automatiquement. Si vous lancez une autre source sur l'enceinte, EncoreCast lui laisse la place.

## Ce qu'il vous faut

- Windows 10 ou 11, sur le même réseau que l'enceinte
- Une enceinte compatible DLNA (UPnP MediaRenderer)
- [swyh-rs](https://github.com/dheijl/swyh-rs), qui capture et diffuse le son
- Une sortie audio Windows réglée sur 44,1 kHz ; les autres fréquences ne fonctionnent pas encore

## Installation

Il n'y a pas encore d'installateur. Pour compiler le projet, il vous faut Git, [Rust](https://rustup.rs) 1.90 ou version ultérieure et les Microsoft C++ Build Tools.

```powershell
winget install dheijl.swyh-rs
git clone https://github.com/skydreamer0/encorecast.git
cd encorecast
cargo build --release
cargo build --release --manifest-path app/src-tauri/Cargo.toml
Copy-Item app\src-tauri\target\release\EncoreCast-Tray.exe target\release\
```

Gardez `EncoreCast-Tray.exe` et `encorecast.exe` dans le même dossier. Ouvrez `EncoreCast-Tray.exe` pour afficher le panneau de la barre des tâches, ou utilisez les commandes ci-dessous.

## Utilisation

Remplacez l'adresse et le nom de sortie par les vôtres :

```powershell
cd target\release
.\encorecast devices
.\encorecast add 192.0.2.10
.\encorecast sources
.\encorecast start --source "Realtek Digital Output" --volume 15
.\encorecast doctor
.\encorecast stop
```

- Si `devices` trouve votre enceinte, vous pouvez ignorer `add`.
- `sources` affiche les sorties Windows que l'on peut capturer. Choisissez-en une où rien n'est branché, puis sélectionnez-la dans votre lecteur : le son ne sortira que de l'enceinte.
- Le son arrive avec quelques secondes de retard. C'est adapté à la musique, pas aux vidéos ni aux jeux.

## Autres fonctions

- **Panneau de la barre des tâches :** pochette, commandes Spotify, volume, minuterie de veille et raccourcis. [Guide du panneau](../../docs/panel.md)
- **iPhone et Siri :** pilotage depuis une page web ou un raccourci. Désactivé par défaut. [Guide Siri](../../docs/siri.md) Le raccourci Siri prêt à l’emploi n’existe pour l’instant qu’en chinois traditionnel. La page pour téléphone vient d'être repensée et n'a pas encore été vérifiée sur un vrai iPhone.
- **Scènes :** retour à la maison, matin, coucher et départ. Elles se programment selon les jours de la semaine, et le volume peut monter progressivement pour vous réveiller. [Guide des scènes](../../docs/scenes.md)
- **Connexion automatique :** se connecte quand Spotify démarre et se déconnecte après 10 minutes de silence. Désactivée par défaut. Cette fonction est récente et la déconnexion automatique n'a pas encore été confirmée sur une vraie enceinte.
- **Deux sorties à la fois :** utilisez un écran ou un casque en même temps que l'enceinte. L'alignement automatique est expérimental.

## Pour les agents IA

Ajoutez `--json` à une commande pour obtenir un seul objet JSON, et lancez `encorecast schema` pour voir toutes les commandes et tous les codes d'erreur. EncoreCast est aussi un serveur MCP via stdio :

```json
{
  "mcpServers": {
    "encorecast": {
      "command": "C:\\path\\to\\encorecast.exe",
      "args": ["mcp"]
    }
  }
}
```

Tous les détails sont dans [AGENTS.md](../../AGENTS.md).

## Compatibilité

| Enceinte | État |
|---|---|
| Harman Kardon Onyx (2013) | Fonctionne (LPCM 16 bits / 44,1 kHz). Un essai de 60 minutes s'est déroulé sans interruption ; un autre jour, avec un mauvais Wi-Fi, le son a coupé à plusieurs reprises. La reprise après une coupure de courant n'est pas testée. |
| Toutes les autres | Non testé |

Vous avez une autre enceinte ? Ouvrez une issue en indiquant le modèle et le résultat. Retirez d'abord les adresses IP et les numéros de série.

## Bon à savoir

- Le PC doit être allumé et ne pas être en veille. Tant que du son est diffusé sur l'enceinte, EncoreCast empêche la mise en veille du PC pour inactivité ; pour désactiver : `encorecast awake off`.
- Un tampon plus grand réduit généralement les coupures : `encorecast buffer 5`. Le démarrage et la pause sont alors plus lents.
- Le contrôle par téléphone utilise HTTP sans chiffrement, et son adresse équivaut à un mot de passe. Utilisez-le uniquement sur un réseau domestique de confiance et n'exposez jamais son port sur Internet.

## Licence

[MIT](../../LICENSE). Voir aussi les [mentions des logiciels tiers](../../THIRD_PARTY_NOTICES.md). EncoreCast est un projet indépendant, sans lien avec Harman Kardon, Spotify, Apple ou Microsoft.
