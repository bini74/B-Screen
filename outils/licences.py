#!/usr/bin/env python3
"""Mentions des composants Rust compilés dans B-Screen (pour le Mac), avec le texte de leur licence.

Les licences MIT, BSD, Apache… demandent que leurs mentions accompagnent l'app : ce fichier
(assets/licences/composants.txt) est joint à l'app et montré dans Réglages › Crédits.

Seules les dépendances réellement compilées pour le Mac sont prises (ni celles des tests, ni
celles d'autres systèmes). Relancer après un changement de dépendances :

    python3 outils/licences.py
"""
import json
import pathlib
import subprocess
import sys

RACINE = pathlib.Path(__file__).resolve().parent.parent
SORTIE = RACINE / "assets/licences/composants.txt"
MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy of this software
and associated documentation files (the "Software"), to deal in the Software without restriction,
including without limitation the rights to use, copy, modify, merge, publish, distribute,
sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or
substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT
NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT
OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
"""
NOMS = ("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE", "COPYRIGHT")


def main() -> int:
    meta = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--filter-platform", "aarch64-apple-darwin"],
        cwd=RACINE,
    ))
    paquets = {p["id"]: p for p in meta["packages"]}
    noeuds = {n["id"]: n for n in meta["resolve"]["nodes"]}
    depart = next(p["id"] for p in meta["packages"] if p["name"] == "bscreen")
    vus, pile = set(), [depart]
    while pile:
        ident = pile.pop()
        if ident in vus:
            continue
        vus.add(ident)
        for dep in noeuds[ident]["deps"]:
            # Seulement ce qui finit dans l'app (pas les tests ni les outils de compilation).
            if any(k["kind"] is None for k in dep["dep_kinds"]):
                pile.append(dep["pkg"])
    tiers = sorted(
        (paquets[i] for i in vus if paquets[i]["source"]),
        key=lambda p: (p["name"].lower(), p["version"]),
    )
    morceaux = [
        "Composants libres inclus dans B-Screen\n"
        "======================================\n\n"
        "B-Screen est un logiciel propriétaire (voir LICENSE). Il contient les composants Rust\n"
        "ci-dessous, chacun sous sa propre licence, reproduite à la suite.\n"
        "B-Screen is proprietary software (see LICENSE). It contains the Rust components below,\n"
        "each under its own licence, reproduced below.\n\n",
    ]
    textes_vus: dict[str, str] = {}
    sans_texte = []
    for p in tiers:
        dossier = pathlib.Path(p["manifest_path"]).parent
        fichiers = sorted(f for f in dossier.iterdir() if f.is_file() and f.name.upper().startswith(NOMS))
        if p.get("license_file"):
            fichiers.append(dossier / p["license_file"])
        morceaux.append(f"--- {p['name']} {p['version']} — {p.get('license') or 'voir le texte'}\n")
        if p.get("repository"):
            morceaux.append(f"    {p['repository']}\n")
        if not fichiers:
            sans_texte.append(p["name"])
        for f in dict.fromkeys(fichiers):
            try:
                texte = f.read_text(errors="replace").strip()
            except OSError:
                continue
            # Une même licence mot pour mot (Apache 2.0 sans nom) n'est écrite qu'une fois.
            if texte in textes_vus:
                morceaux.append(f"    ({f.name} : même texte que pour {textes_vus[texte]})\n")
                continue
            textes_vus[texte] = p["name"]
            morceaux.append(f"\n{texte}\n\n")
        morceaux.append("\n")
    if sans_texte:
        morceaux.append(
            "--- Textes de référence / Reference texts\n\n"
            "Les composants publiés sans fichier de licence (" + ", ".join(sans_texte) + ") sont sous\n"
            "les licences SPDX indiquées ci-dessus, dont voici les textes : Apache 2.0 dans\n"
            "Apache-2.0.txt (joint), et MIT :\n\n" + MIT + "\n"
        )
    SORTIE.parent.mkdir(parents=True, exist_ok=True)
    SORTIE.write_text("".join(morceaux))
    print(f"{len(tiers)} composants, {SORTIE.stat().st_size // 1024} Ko → {SORTIE.relative_to(RACINE)}")
    if sans_texte:
        print("sans fichier de licence (mention SPDX seulement) :", ", ".join(sans_texte))
    return 0


if __name__ == "__main__":
    sys.exit(main())
