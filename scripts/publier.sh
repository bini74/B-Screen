#!/bin/bash
# Publie une version de B-Screen pour les autres : signée « Developer ID », notarisée par Apple,
# puis préparée pour le serveur de l'éditeur (mises à jour Sparkle et image d'installation).
#
#   scripts/publier.sh "Ce qui change dans cette version"
#
# Il faut, dans ~/.config/b-screen/distribution.env (hors du dépôt) :
#   BSCREEN_IDENTITE="Developer ID Application: … (ÉQUIPE)"   certificat du programme développeur Apple
#   BSCREEN_NOTARISATION_PROFIL=bscreen    profil de notarytool (xcrun notarytool store-credentials)
#   BSCREEN_MAJ_URL=https://…/appcast.xml  la liste des versions, sur le serveur
#   BSCREEN_MAJ_CLE=…                      la clé publique EdDSA (assets/Sparkle/bin/generate_keys)
#   BSCREEN_RAPPORTS_URL=https://…         où arrivent les rapports de plantage (facultatif)
#   BSCREEN_MAJ_DEPOT=compte@serveur:/chemin/   où déposer les fichiers (facultatif : sinon à la main)
#
# Résultat : dist/maj/ (B-Screen-<version>-<build>.zip, ses notes, appcast.xml : la liste signée, avec
# les mises à jour partielles depuis les versions gardées) et dist/B-Screen.dmg (installation).
set -euo pipefail
cd "$(dirname "$0")/.."

CONFIG="${BSCREEN_DISTRIBUTION:-$HOME/.config/b-screen/distribution.env}"
[[ -f "$CONFIG" ]] || { echo "réglages de distribution absents : $CONFIG" >&2; exit 1; }
set -a; source "$CONFIG"; set +a
for variable in BSCREEN_IDENTITE BSCREEN_NOTARISATION_PROFIL BSCREEN_MAJ_URL BSCREEN_MAJ_CLE; do
	[[ -n "${!variable:-}" ]] || { echo "$variable manque dans $CONFIG" >&2; exit 1; }
done
[[ "$BSCREEN_IDENTITE" == Developer\ ID\ Application* ]] || {
	echo "il faut un certificat « Developer ID Application » (programme développeur Apple)" >&2
	exit 1
}
NOTES="${1:-}"
[[ -n "$NOTES" ]] || { echo "usage : scripts/publier.sh \"ce qui change\"" >&2; exit 2; }

scripts/empaqueter.sh release --sans-installer
APP=target/B-Screen.app
VERSION=$(/usr/libexec/PlistBuddy -c "Print :CFBundleShortVersionString" "$APP/Contents/Info.plist")
BUILD=$(/usr/libexec/PlistBuddy -c "Print :CFBundleVersion" "$APP/Contents/Info.plist")
mkdir -p dist/maj
TEMP=$(mktemp -d)
trap '/bin/rm -rf "$TEMP"' EXIT

echo "notarisation de l'app (quelques minutes)…"
ditto -c -k --keepParent "$APP" "$TEMP/notariser.zip"
xcrun notarytool submit "$TEMP/notariser.zip" --keychain-profile "$BSCREEN_NOTARISATION_PROFIL" --wait
xcrun stapler staple "$APP"
spctl --assess --type execute --verbose "$APP"

# La mise à jour (Sparkle) : l'app notarisée, zippée, avec ses notes.
ARCHIVE="dist/maj/B-Screen-$VERSION-$BUILD.zip"
ditto -c -k --sequesterRsrc --keepParent "$APP" "$ARCHIVE"
printf '<ul><li>%s</li></ul>\n' "$NOTES" > "dist/maj/B-Screen-$VERSION-$BUILD.html"

# L'image d'installation : l'app et un raccourci vers Applications, signée et notarisée.
mkdir -p "$TEMP/dmg"
cp -R "$APP" "$TEMP/dmg/"
ln -s /Applications "$TEMP/dmg/Applications"
/bin/rm -f dist/B-Screen.dmg
hdiutil create -quiet -volname "B-Screen" -srcfolder "$TEMP/dmg" -fs APFS -format ULFO dist/B-Screen.dmg
codesign --force --timestamp --sign "$BSCREEN_IDENTITE" dist/B-Screen.dmg
xcrun notarytool submit dist/B-Screen.dmg --keychain-profile "$BSCREEN_NOTARISATION_PROFIL" --wait
xcrun stapler staple dist/B-Screen.dmg

# La liste des versions : signée avec la clé privée de l'éditeur (Trousseau), mises à jour
# partielles calculées depuis les trois dernières versions gardées dans dist/maj/.
ls -t dist/maj/B-Screen-*.zip | tail -n +4 | while read -r vieux; do /bin/rm -f "$vieux" "${vieux%.zip}.html"; done
BASE="${BSCREEN_MAJ_URL%/*}/"
assets/Sparkle/bin/generate_appcast --download-url-prefix "$BASE" --release-notes-url-prefix "$BASE" \
	--maximum-deltas 3 -o dist/maj/appcast.xml dist/maj/
echo "prêt : dist/maj/ ($(ls dist/maj | tr '\n' ' ')) et dist/B-Screen.dmg"

if [[ -n "${BSCREEN_MAJ_DEPOT:-}" ]]; then
	rsync -av dist/maj/ dist/B-Screen.dmg "$BSCREEN_MAJ_DEPOT"
	echo "déposé sur $BSCREEN_MAJ_DEPOT"
else
	echo "à déposer sur le serveur, à côté de $BSCREEN_MAJ_URL"
fi
