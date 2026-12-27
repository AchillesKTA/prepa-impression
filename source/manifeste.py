# -*- coding: utf-8 -*-
"""Write plugin.json for Prépa impression and pack the plugin folder `dev/` (and a zip)."""
import json
import os
import shutil
import sys
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

ID = "prepa-impression"
NAME = "Prépa impression"
VERSION = "0.9.4"
HERE = Path(__file__).resolve().parent
COMPONENT = Path(os.environ["TEMP"]) / "prepa-impression-component.wasm"


def visible(field, *values):
    return {"field": field, "in": list(values)} if len(values) > 1 else {"field": field, "eq": values[0]}


preparer = {
    "name": "preparer",
    "effect": "edit",
    "dialog_hook": True,
    "slots": [
        {"kind": "ribbon", "name": "Model", "label": NAME},
        {"kind": "menu", "name": NAME},
    ],
    "input_schema": {
        "type": "object",
        "title": NAME,
        "x-solidcraft-field-order": "declared",
        "x-solidcraft-sections": "collapsible",
        "description": (
            "1) Choisis les corps à imprimer (rien n'est pris automatiquement). "
            "2) Plateau / Mise à jour. "
            "3) La même liste apparaît dans « Corps à bouger » : garde un seul corps pour le tourner. "
            "4) Rotations / X/Y → Mise à jour. 5) Exécuter à la fin."
        ),
        "required": [],
        "properties": {
            "corps": {
                "type": "array",
                "title": "Corps",
                "description": (
                    "Choisis toi-même les pièces à préparer. "
                    "Aucun corps n'est ajouté automatiquement."
                ),
                "minItems": 0,
                "x-solidcraft-selection": {"version": 1, "accept": ["body"]},
                "x-solidcraft-section": "1. Corps à imprimer",
            },
            "mise_a_jour": {
                "type": "boolean",
                "title": "Mise à jour",
                "default": True,
                "description": (
                    "Rafraîchit l'aperçu (Z=0, écart, rotations / X/Y). "
                    "Exécuter seulement à la fin."
                ),
                "x-solidcraft-section": "2. Plateau",
            },
            "a_plat": {
                "type": "boolean",
                "title": "Mettre à plat (face → XY)",
                "default": True,
                "description": "Si une face plane horizontale existe ; sinon seule la descente à Z=0 est faite.",
            },
            "axe": {
                "type": "string",
                "title": "Écartement selon",
                "default": "X",
                "oneOf": [
                    {"const": "X", "title": "Axe X"},
                    {"const": "Y", "title": "Axe Y"},
                    {"const": "aucun", "title": "Aucun (libre seulement)"},
                ],
            },
            "ecart": {
                "type": "number",
                "title": "Écartement bord à bord (mm)",
                "default": 8,
                "minimum": 0,
                "maximum": 200,
                "unit": "mm",
                "x-solidcraft-visible-when": visible("axe", "X", "Y"),
            },
            "recreer": {
                "type": "boolean",
                "title": "Recréer",
                "default": False,
                "description": "Efface la prépa et recommence.",
            },
            "corps_actif": {
                "type": "array",
                "title": "Corps à bouger",
                "description": (
                    "Même liste que « Corps » (reportée automatiquement). "
                    "Ouvre la flèche pour voir les noms. "
                    "Garde UN seul corps pour appliquer rotations / X/Y."
                ),
                "minItems": 0,
                "x-solidcraft-selection": {"version": 1, "accept": ["body"]},
                "x-solidcraft-section": "3. Corps à bouger",
            },
            "c_rx": {
                "type": "number",
                "title": "Rotation X (°)",
                "default": 0,
                "minimum": -360,
                "maximum": 360,
                "unit": "deg",
            },
            "c_ry": {
                "type": "number",
                "title": "Rotation Y (°)",
                "default": 0,
                "minimum": -360,
                "maximum": 360,
                "unit": "deg",
            },
            "c_rz": {
                "type": "number",
                "title": "Rotation Z (°)",
                "default": 0,
                "minimum": -360,
                "maximum": 360,
                "unit": "deg",
            },
            "c_x": {
                "type": "number",
                "title": "X (mm)",
                "default": 0,
                "minimum": -2000,
                "maximum": 2000,
                "unit": "mm",
                "description": "Retouche libre sur X après les rotations.",
            },
            "c_y": {
                "type": "number",
                "title": "Y (mm)",
                "default": 0,
                "minimum": -2000,
                "maximum": 2000,
                "unit": "mm",
                "description": "Retouche libre sur Y après les rotations.",
            },
        },
    },
}

restaurer = {
    "name": "restaurer",
    "effect": "edit",
    "dialog_hook": False,
    "slots": [
        {"kind": "ribbon", "name": "Model", "label": "Restaurer après impression"},
        {"kind": "menu", "name": "Restaurer après impression"},
    ],
    "input_schema": {
        "type": "object",
        "title": "Restaurer après impression",
        "x-solidcraft-field-order": "declared",
        "x-solidcraft-preview": False,
        "description": "Supprime la prépa : les pièces retrouvent leur pose d'avant.",
        "required": [],
        "properties": {
            "confirmer": {
                "type": "boolean",
                "title": "Confirmer la restauration",
                "default": True,
            },
        },
    },
}

manifest = {
    "id": ID,
    "name": NAME,
    "version": VERSION,
    "description": "Sélection manuelle → report liste → rotations → Exécuter.",
    "capabilities": ["commands@0.1", "dialog@0.1"],
    "runtime": {
        "module": f"{ID}.wasm",
        "commands": [
            "document.inspect",
            "document.metadata",
            "document.metadata.set",
            "document.metadata.remove",
            "model.faces",
            "inspect.measure",
            "solid.align",
            "solid.move",
            "parameters.add",
            "parameters.change",
            "parameters.list",
            "timeline.group",
            "timeline.delete",
            "plugin.preview",
        ],
        "entries": [preparer, restaurer],
        "limits": {"fuel": 2000000000, "memory_mib": 64, "deadline_ms": 30000},
    },
}

dev = HERE / "dev" / ID
dev.mkdir(parents=True, exist_ok=True)
(dev / "plugin.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
shutil.copyfile(COMPONENT, dev / f"{ID}.wasm")
zip_path = HERE.parent / "paquets" / f"{ID}-{VERSION}.zip"
zip_path.parent.mkdir(parents=True, exist_ok=True)
with ZipFile(zip_path, "w", compression=ZIP_DEFLATED) as archive:
    archive.write(dev / "plugin.json", "plugin.json")
    archive.write(dev / f"{ID}.wasm", f"{ID}.wasm")
if "--quiet" not in sys.argv:
    print("dev", dev, "zip", zip_path)
