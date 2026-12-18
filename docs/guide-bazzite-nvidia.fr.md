# Guide VIctory sous Bazzite (NVIDIA)

Dec 5, 2026 · @Sébastien

## Avant de commencer

Ce guide fait tourner l'émulateur Xbox Series VIctory sous Bazzite Linux avec une carte NVIDIA, grâce au projet Linux de Brayan ([VIctory-linux](https://github.com/BrayanOfficiel/VIctory-linux)) et à sa version par défaut, VIctory-Neo. Résultat obtenu sur un PC portable RTX 4070 8 Go : environ 21 images par seconde, 42 avec la génération d'images.

- **Vos propres fichiers de jeu** : ce guide ne fournit aucun fichier de jeu et n'explique pas comment les obtenir. Il part du principe que vous possédez le jeu et que ses fichiers sont déjà dans un dossier, ici `~/GTA6-Game`.
- **Aucun exécutable venu d'ailleurs** : tout se compile depuis les pages GitHub officielles des projets cités. Les « versions PC » et les installateurs « Setup GTA VI » qui circulent sur TikTok ou ailleurs sont des faux, souvent des virus.
- **Un fichier téléchargé se vérifie** : comparez son empreinte (`sha256sum nom-du-fichier`) avec celle affichée sur la page GitHub des versions.
- **Projet expérimental** : plantages, effets manquants et changements fréquents sont normaux.

## Ce qu'il faut

| Élément | Minimum conseillé | Testé sur |
| --- | --- | --- |
| Carte graphique | NVIDIA 8 Go, Resizable BAR activé | RTX 4070 Laptop 8 Go |
| Processeur | Le plus rapide possible (c'est lui qui limite) | Core i7-13620H |
| Mémoire vive | 32 Go (le jeu peut en occuper plus de 30) | 38 Go utilisables |
| Système | Bazzite, image NVIDIA open, à jour | Bazzite 45.20261203 |
| Pilote NVIDIA | Celui fourni par Bazzite | 620.73.04 |
| Espace disque | Plusieurs dizaines de Go en plus du jeu (outils, compilation, caches) | — |

Il faut aussi :

- **git** (déjà présent sur la plupart des installations Bazzite) ;
- **une distrobox** pour compiler, décrite à l'étape 1 ;
- **le fichier d3dcompiler\_47.dll en version 10.0**, copié depuis une installation Windows 10 ou 11 que vous possédez (étape 3).

## Étapes 1 à 3 : préparer l'installation

Toutes les commandes se collent dans le terminal (Konsole) avec **Ctrl+Maj+V**, puis **Entrée**.

### Étape 1 : créer la distrobox de compilation

La compilation se fait dans une distrobox, pas directement sur Bazzite : la version Neo a besoin de l'outil clang-cl, absent du système de base. À faire une seule fois.

```
distrobox create --name victory --image registry.fedoraproject.org/fedora:43
distrobox enter victory
```

Puis, dans la distrobox :

```
sudo dnf install -y git gcc clang lld llvm
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source ~/.cargo/env
rustup target add x86_64-pc-windows-msvc
cargo install cargo-xwin --locked
exit
```

Rust vient de son site officiel ([rustup.rs](https://rustup.rs)). L'installation de cargo-xwin prend plusieurs minutes. Ces commandes ont été vérifiées le 5 décembre 2026 sur une distrobox neuve.

### Étape 2 : récupérer VIctory-linux

```
git clone https://github.com/BrayanOfficiel/VIctory-linux.git ~/victory-brayan
```

### Étape 3 : placer d3dcompiler\_47.dll

C'est l'étape qui évite l'écran noir sur NVIDIA. Il faut la version **10.0.x** de Windows 10 ou 11 : la version 6.3.9600 (Windows 8.1), installée par Firefox ou winetricks, ne sait pas compiler les shaders cs\_5\_1 du jeu.

1. Créez le dossier : `mkdir -p ~/.local/share/victory`
2. Copiez-y `d3dcompiler_47.dll`, pris dans `C:\Windows\System32` d'une installation Windows 10 ou 11 que vous possédez.
3. Le script de compilation vérifie la version tout seul et s'arrête si c'est une 6.x.

## Étapes 4 et 5 : compiler et lancer

### Étape 4 : compiler VIctory-Neo

```
distrobox enter victory -- ~/victory-brayan/scripts/base.sh victory-neo 2>&1 | tee ~/neo-build.log
```

La compilation prend plusieurs minutes. Elle est réussie si le terminal rend la main sans « build failed » à la fin. Le journal complet reste dans `~/neo-build.log` en cas de souci.

### Étape 5 : lancer le jeu

```
cd ~/victory-brayan && ./run.sh ~/GTA6-Game/game_scarlett_master.exe
```

- Donnez le chemin complet du fichier `.exe` : avec le seul dossier, le script peut répondre « 0 .exe files ».
- Au premier lancement, le jeu prépare environ 1 500 shaders : environ 5 minutes sur la machine de test, sans rien toucher. Ils restent en cache pour les lancements suivants.
- Pendant ce temps, branchez le chargeur et passez le mode d'alimentation sur **Performance** (icône batterie, en bas à droite).

## Réglages conseillés et résultats

En jeu, **F1** ouvre le menu des réglages (flèches haut/bas pour choisir, gauche/droite pour changer). Sur la machine de test, c'est le processeur qui limite : baisser les graphismes n'aide pas.

| Réglage (menu F1) | Valeur conseillée |
| --- | --- |
| Console | Series S (faster) |
| Frame generation | 2X |
| Frame gen type | FSR 3 |
| DLSS | Off |

Résultat sur RTX 4070 Laptop 8 Go, i7-13620H, Bazzite, version Neo du 3 décembre 2026, 1280×720, devant la fenêtre de la cellule : **20 à 21 images par seconde rendues, 41 à 43 avec la génération d'images**. Pour comparaison, Brayan annonce 20 à 22 sur une RX 6950 XT.

- Fermez Firefox et les autres applications pendant que vous jouez : elles prennent du temps au processeur.
- L'affichage en haut à droite indique ce qui limite (« LIMIT: YOUR CPU » ou « YOUR GPU ») et quoi essayer.
- Les « draws skipped » sont des effets que l'émulateur ne sait pas encore traduire : rien à faire de votre côté.

## Mettre à jour

Brayan publie souvent des correctifs. Pour les récupérer :

```
cd ~/victory-brayan && git pull
distrobox enter victory -- ~/victory-brayan/scripts/base.sh victory-neo 2>&1 | tee ~/neo-build.log
./run.sh ~/GTA6-Game/game_scarlett_master.exe
```

- Prévoyez une nouvelle préparation des shaders au premier lancement qui suit.
- Avant une mise à jour, une sauvegarde ne coûte rien : `cp -a ~/victory-brayan ~/victory-brayan-sauvegarde`.
- Pensez aussi à mettre Bazzite à jour de temps en temps (`ujust update`, puis redémarrage) : le pilote NVIDIA arrive par là.

## Dépannage

| Ce que vous voyez | Cause | Solution |
| --- | --- | --- |
| Écran noir en jeu sur NVIDIA | d3dcompiler\_47.dll en version 6.3.9600 (Windows 8.1) | Mettre la version 10.0.x dans `~/.local/share/victory/` (étape 3) |
| « failed to find tool clang-cl » puis « build failed » | Compilation lancée directement sur Bazzite | Compiler dans la distrobox (étape 4) |
| « usage: ./run.sh \<game folder…> » | Chemin du jeu oublié | Ajouter le chemin après `./run.sh` |
| « 0 .exe files in … » | Le script ne trouve pas l'exécutable dans le dossier | Donner le chemin complet du fichier `.exe` |
| Une variable `VICTORY_…` n'a aucun effet | Neo efface les variables `VICTORY_*` au lancement | La passer avec l'option `--set` de run.sh |
| Le jeu rame, « LIMIT: YOUR CPU » | Processeur saturé | Mode Performance, chargeur branché, applications fermées |

Toujours bloqué ? Ouvrez un ticket sur la [page de VIctory-linux](https://github.com/BrayanOfficiel/VIctory-linux/issues), avec votre carte graphique, la version de Bazzite et le journal complet en pièce jointe (`~/neo-build.log` pour la compilation).

## Sources

- [BrayanOfficiel/VIctory-linux](https://github.com/BrayanOfficiel/VIctory-linux) : projet, README et tickets #2 à #7
- [isaac-btw/AmericasLauncher-linux](https://github.com/isaac-btw/AmericasLauncher-linux) : lanceur graphique pour Linux, qui sait lancer Neo
- [rustup.rs](https://rustup.rs) : installation officielle de Rust
