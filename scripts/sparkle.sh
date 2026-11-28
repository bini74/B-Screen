#!/bin/bash
# Récupère Sparkle (mises à jour automatiques des apps Mac) dans assets/Sparkle/, une seule fois.
#
# Source : https://github.com/sparkle-project/Sparkle (licence MIT, voir assets/Sparkle/LICENSE),
# version figée et vérifiée par son empreinte SHA-256 : une archive modifiée est refusée.
# On garde le framework (joint à l'app) et les outils de l'éditeur (generate_keys, sign_update).
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION=2.6.4
EMPREINTE=50612a06038abc931f16011d7903b8326a362c1074dabccb718404ce8e585f0b
DOSSIER=assets/Sparkle

if [[ -d "$DOSSIER/Sparkle.framework" && -x "$DOSSIER/bin/sign_update" ]]; then
	exit 0
fi
TEMP=$(mktemp -d)
trap '/bin/rm -rf "$TEMP"' EXIT
curl -fsSL --retry 2 --max-time 300 -o "$TEMP/sparkle.tar.xz" \
	"https://github.com/sparkle-project/Sparkle/releases/download/$VERSION/Sparkle-$VERSION.tar.xz"
VUE=$(shasum -a 256 "$TEMP/sparkle.tar.xz" | cut -d' ' -f1)
if [[ "$VUE" != "$EMPREINTE" ]]; then
	echo "Sparkle $VERSION : empreinte inattendue ($VUE), rien n'est installé" >&2
	exit 1
fi
mkdir -p "$TEMP/extrait" "$DOSSIER"
tar -xf "$TEMP/sparkle.tar.xz" -C "$TEMP/extrait"
/bin/rm -rf "$DOSSIER/Sparkle.framework" "$DOSSIER/bin"
cp -R "$TEMP/extrait/Sparkle.framework" "$DOSSIER/"
mkdir -p "$DOSSIER/bin"
cp "$TEMP/extrait/bin/generate_keys" "$TEMP/extrait/bin/sign_update" "$TEMP/extrait/bin/generate_appcast" "$DOSSIER/bin/"
cp "$TEMP/extrait/LICENSE" "$DOSSIER/LICENSE"
echo "Sparkle $VERSION installé dans $DOSSIER"
