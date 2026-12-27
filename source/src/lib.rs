//! Prépa impression — à plat Z=0, écartement bord à bord (X ou Y), rotations, aperçu collé au plateau.

wit_bindgen::generate!({ path: "wit", world: "command-dialog-plugin" });

use craft::plugin::commands;
use craft::plugin::types::{FieldFailure, PluginError};
use exports::craft::plugin::dialog_provider::Guest as DialogGuest;
use exports::craft::plugin::entry::Guest as EntryGuest;
use serde_json::{Map, Value, json};

const META: &str = "com.solidcraft.prepa-impression";
const MAX_CORPS: usize = 6;

struct Plugin;

impl EntryGuest for Plugin {
    fn execute(entry: String, params: String) -> Result<String, PluginError> {
        match entry.as_str() {
            "preparer" => preparer(&params),
            "restaurer" => restaurer(&params),
            _ => Err(invalid("entry", format!("entrée inconnue : {entry}"))),
        }
    }
}

impl DialogGuest for Plugin {
    fn update_fields(entry: String, values: String) -> Result<String, PluginError> {
        if entry != "preparer" {
            return Ok("{}".into());
        }
        let parsed: Value = serde_json::from_str(&values).unwrap_or(json!({}));
        let mut patch = Map::new();

        // Aucun appel hôte : le hook a un budget trop petit pour lire le document.
        // On recopie tels quels les objets déjà choisis dans « Corps ».
        let selected_items = parsed
            .get("corps")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let selected = bodies_from_key(parsed.get("corps"));
        let actifs = bodies_from_key(parsed.get("corps_actif"));

        let liste = if selected.is_empty() {
            "(aucun)".to_string()
        } else {
            selected.join("\n")
        };

        let mut actif_patch = Map::new();
        let same = selected.len() == actifs.len()
            && selected.iter().all(|s| actifs.iter().any(|a| a == s));
        let subset = !actifs.is_empty()
            && actifs.len() < selected.len()
            && actifs.iter().all(|a| selected.iter().any(|s| s == a));
        // Liste vide ou noms hors de la section 1 : on recopie la section 1.
        // Sous-ensemble (un seul corps à tourner) : on laisse le choix.
        if !selected_items.is_empty() && !same && !subset {
            actif_patch.insert("value".into(), Value::Array(selected_items));
        }
        if selected.is_empty() {
            actif_patch.insert("hint".into(), json!("Choisis d'abord les corps en section 1."));
        } else if actifs.len() == 1 && subset || (selected.len() == 1 && same) {
            let name = actifs.first().or(selected.first()).map(|s| s.as_str()).unwrap_or("");
            actif_patch.insert(
                "hint".into(),
                json!(format!("{liste}\n→ {name}")),
            );
        } else {
            actif_patch.insert(
                "hint".into(),
                json!(format!("{liste}\nGarde un seul nom pour le tourner.")),
            );
        }
        patch.insert("corps_actif".into(), Value::Object(actif_patch));
        Ok(Value::Object(patch).to_string())
    }
}

fn bodies_from_key(value: Option<&Value>) -> Vec<String> {
    let mut names = Vec::new();
    let Some(list) = value.and_then(|v| v.as_array()) else {
        return names;
    };
    for item in list {
        if let Some(name) = extract_body_name(item) {
            if !name.is_empty() && !names.iter().any(|x| x == &name) {
                names.push(name);
            }
        }
    }
    names.truncate(MAX_CORPS);
    names
}

type V = [f64; 3];

#[derive(Clone)]
struct Piece {
    body: String,
    n: u32,
}

struct BBox {
    min: V,
    max: V,
}

impl BBox {
    fn size(&self) -> V {
        [self.max[0] - self.min[0], self.max[1] - self.min[1], self.max[2] - self.min[2]]
    }

    fn center(&self) -> V {
        [
            (self.min[0] + self.max[0]) / 2.0,
            (self.min[1] + self.max[1]) / 2.0,
            (self.min[2] + self.max[2]) / 2.0,
        ]
    }
}

fn preparer(params: &str) -> Result<String, PluginError> {
    let parsed: Value = serde_json::from_str(params).map_err(|e| invalid("params", e))?;
    let preview = is_preview();
    let existing = load_pieces().unwrap_or_default();

    if !existing.is_empty() && !flag(&parsed, "recreer", false) {
        return mettre_a_jour(&existing, &parsed, preview);
    }
    if !existing.is_empty() && flag(&parsed, "recreer", false) {
        clear_prepa(&existing)?;
    }

    // Jamais « tous les corps » : l'utilisateur doit choisir dans « Corps ».
    let mut bodies = bodies_from_selection(&parsed)?;
    if bodies.is_empty() {
        return Err(invalid(
            "corps",
            "choisis les corps à imprimer (rien n'est pris automatiquement)",
        ));
    }
    let mut uniq = Vec::new();
    for b in bodies {
        if !uniq.iter().any(|x| x == &b) {
            uniq.push(b);
        }
    }
    bodies = uniq;
    if bodies.len() > MAX_CORPS {
        return Err(invalid(
            "corps",
            format!("maximum {MAX_CORPS} corps ({} sélectionnés)", bodies.len()),
        ));
    }

    let flat = flag(&parsed, "a_plat", true);
    let gap = number(&parsed, "ecart", 8.0)?;
    let axis = parsed
        .get("axe")
        .and_then(|v| v.as_str())
        .unwrap_or("X");

    let before = timeline_ids()?;
    let mut pieces = Vec::new();
    let mut report = Vec::new();

    // 1) À plat (si face horizontale sûre) + toujours Z=0.
    // Important : un solid.align qui échoue abortit TOUT le plugin — on n'appelle
    // align que sur une face avec normale ≈ ±Z (sinon descente Z seulement).
    for body in &bodies {
        let mut note = json!({"corps": body});
        let mut a_plat_ok = false;
        if flat {
            if let Some(point) = horizontal_face_point(body) {
                run(
                    "solid.align",
                    json!({
                        "bodies": [body],
                        "from": {"snap": "face_center", "at": point},
                        "to_plane": "XY",
                        "flip": true,
                        "name": format!("À plat {body}"),
                    }),
                )?;
                a_plat_ok = true;
            }
        }
        drop_to_bed(body)?;
        note["a_plat"] = json!(a_plat_ok);
        note["z0"] = json!(true);
        report.push(note);
    }

    // 2) Paramètres + moves (rotations puis translation numérique X/Y/Z).
    for (i, body) in bodies.iter().enumerate() {
        let n = (i + 1) as u32;
        let c = bbox(body)?.center();

        add_param(&format!("Prepa{n}_Rx"), 0.0, "deg", &format!("Prépa {body} : rotation X"))?;
        add_param(&format!("Prepa{n}_Ry"), 0.0, "deg", &format!("Prépa {body} : rotation Y"))?;
        add_param(&format!("Prepa{n}_Rz"), 0.0, "deg", &format!("Prépa {body} : rotation Z"))?;
        add_param(&format!("Prepa{n}_X"), 0.0, "mm", &format!("Prépa {body} : translation X"))?;
        add_param(&format!("Prepa{n}_Y"), 0.0, "mm", &format!("Prépa {body} : translation Y"))?;
        add_param(&format!("Prepa{n}_Z"), 0.0, "mm", &format!("Prépa {body} : translation Z"))?;

        let origin = json!([c[0], c[1], c[2]]);
        run(
            "solid.move",
            json!({
                "bodies": [body],
                "axis": [1.0, 0.0, 0.0],
                "angle": format!("Prepa{n}_Rx"),
                "origin": origin.clone(),
                "name": format!("Prépa {body} Rx"),
            }),
        )?;
        run(
            "solid.move",
            json!({
                "bodies": [body],
                "axis": [0.0, 1.0, 0.0],
                "angle": format!("Prepa{n}_Ry"),
                "origin": origin.clone(),
                "name": format!("Prépa {body} Ry"),
            }),
        )?;
        run(
            "solid.move",
            json!({
                "bodies": [body],
                "axis": [0.0, 0.0, 1.0],
                "angle": format!("Prepa{n}_Rz"),
                "origin": origin,
                "name": format!("Prépa {body} Rz"),
            }),
        )?;
        // Translation paramétrique : X/Y libres, Z toujours ramené à 0 après.
        run(
            "solid.move",
            json!({
                "bodies": [body],
                "translate": [
                    format!("Prepa{n}_X"),
                    format!("Prepa{n}_Y"),
                    format!("Prepa{n}_Z"),
                ],
                "name": format!("Prépa {body}"),
            }),
        )?;

        pieces.push(Piece {
            body: body.clone(),
            n,
        });
        if let Some(note) = report
            .iter_mut()
            .find(|n| n.get("corps").and_then(|v| v.as_str()) == Some(body.as_str()))
        {
            note["n"] = json!(n);
        }
    }

    // 3) Écartement + Z=0, puis libre du corps choisi dans la liste.
    coller_z_et_ecarter(&pieces, gap, axis)?;
    if let Some(n) = resolve_actif_n(&pieces, &parsed) {
        apply_actif_libre(n, &parsed)?;
    }
    for p in &pieces {
        stick_z(p)?;
    }

    let after = timeline_ids()?;
    let created: Vec<Value> = after.iter().filter(|id| !before.contains(id)).cloned().collect();
    let mut group_id = None;
    if !created.is_empty() {
        let grouped = run(
            "timeline.group",
            json!({"name": "Prépa impression", "features": created}),
        )?;
        group_id = grouped.get("group").cloned();
    }
    if !preview {
        let _ = save_meta(group_id.clone(), &pieces);
    }

    let z_ok = verify_z0(&pieces)?;
    Ok(json!({
        "aperçu": preview,
        "corps": pieces.len(),
        "axe": axis,
        "ecart_mm": round2(gap),
        "z0": z_ok,
        "groupe": group_id,
        "pieces": pieces.iter().map(|p| json!({"corps": p.body, "n": p.n})).collect::<Vec<_>>(),
        "details": report,
        "suite": if preview {
            "Aperçu : ajuste corps par corps avec Mise à jour. Exécuter seulement à la fin."
        } else {
            "Prépa enregistrée. « Restaurer après impression » annule la prépa plus tard."
        },
    })
    .to_string())
}

fn mettre_a_jour(pieces: &[Piece], parsed: &Value, preview: bool) -> Result<String, PluginError> {
    let gap = number(parsed, "ecart", 8.0)?;
    let axis = parsed
        .get("axe")
        .and_then(|v| v.as_str())
        .unwrap_or("X");
    let do_layout = flag(parsed, "mise_a_jour", true);

    let actif_n = resolve_actif_n(pieces, parsed);
    let actif_name = actif_n
        .and_then(|n| pieces.iter().find(|p| p.n == n).map(|p| p.body.clone()))
        .unwrap_or_default();

    // Mise à jour cochée : ré-écarte + applique le libre du corps de la liste.
    // Décochée : libre seul (rots + X/Y), Z=0 quand même.
    if do_layout {
        coller_z_et_ecarter(pieces, gap, axis)?;
    }
    if let Some(n) = actif_n {
        apply_actif_libre(n, parsed)?;
    }
    for p in pieces {
        stick_z(p)?;
    }
    let z_ok = verify_z0(pieces)?;

    Ok(json!({
        "maj": true,
        "aperçu": preview,
        "mise_a_jour": do_layout,
        "axe": axis,
        "ecart_mm": round2(gap),
        "z0": z_ok,
        "actif": actif_name,
        "suite": if preview {
            "Mise à jour appliquée. Enchaîne un autre corps, ou Exécuter à la fin."
        } else {
            "Prépa enregistrée."
        },
    })
    .to_string())
}

/// Corps actif = un seul corps dans « Corps à bouger » (liste reportée depuis Corps).
fn resolve_actif_n(pieces: &[Piece], parsed: &Value) -> Option<u32> {
    let actifs = bodies_from_key(parsed.get("corps_actif"));
    let name = if actifs.len() == 1 {
        actifs.into_iter().next()?
    } else if let Some(s) = parsed.get("corps_actif").and_then(|v| v.as_str()) {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        s.to_string()
    } else {
        return None;
    };
    pieces.iter().find(|p| p.body == name).map(|p| p.n)
}

fn apply_actif_rots(n: u32, parsed: &Value) -> Result<(), PluginError> {
    if let Some(v) = number_opt(parsed, "c_rx") {
        set_param(&format!("Prepa{n}_Rx"), v, "deg")?;
    }
    if let Some(v) = number_opt(parsed, "c_ry") {
        set_param(&format!("Prepa{n}_Ry"), v, "deg")?;
    }
    if let Some(v) = number_opt(parsed, "c_rz") {
        set_param(&format!("Prepa{n}_Rz"), v, "deg")?;
    }
    Ok(())
}

/// Rotations + X/Y du corps actif. Z n'est jamais pris depuis l'UI (reste 0 via stick_z).
fn apply_actif_libre(n: u32, parsed: &Value) -> Result<(), PluginError> {
    apply_actif_rots(n, parsed)?;
    if let Some(v) = number_opt(parsed, "c_x") {
        set_param(&format!("Prepa{n}_X"), v, "mm")?;
    }
    if let Some(v) = number_opt(parsed, "c_y") {
        set_param(&format!("Prepa{n}_Y"), v, "mm")?;
    }
    Ok(())
}

fn stick_z(piece: &Piece) -> Result<(), PluginError> {
    let zmin = bbox(&piece.body)?.min[2];
    if zmin.abs() <= 1e-6 {
        return Ok(());
    }
    let z = param_value(&format!("Prepa{}_Z", piece.n)).unwrap_or(0.0);
    set_param(&format!("Prepa{}_Z", piece.n), z - zmin, "mm")?;
    Ok(())
}

/// Remet le pack, mesure les empattements, place bord à bord (ou Z seul si axe=aucun).
fn coller_z_et_ecarter(pieces: &[Piece], gap: f64, axis: &str) -> Result<(), PluginError> {
    for p in pieces {
        set_param(&format!("Prepa{}_X", p.n), 0.0, "mm")?;
        set_param(&format!("Prepa{}_Y", p.n), 0.0, "mm")?;
        set_param(&format!("Prepa{}_Z", p.n), 0.0, "mm")?;
    }

    let mut boxes = Vec::new();
    for p in pieces {
        boxes.push(bbox(&p.body)?);
    }

    if axis == "aucun" {
        for (p, box_) in pieces.iter().zip(boxes.iter()) {
            set_param(&format!("Prepa{}_Z", p.n), -box_.min[2], "mm")?;
        }
        return Ok(());
    }

    let along_x = axis != "Y";
    let mut cursor = 0.0;
    let mut offsets: Vec<(f64, f64, f64)> = Vec::new();
    for box_ in &boxes {
        let size = box_.size();
        let (dx, dy) = if along_x {
            let dx = cursor - box_.min[0];
            let dy = -box_.center()[1];
            cursor += size[0] + gap;
            (dx, dy)
        } else {
            let dx = -box_.center()[0];
            let dy = cursor - box_.min[1];
            cursor += size[1] + gap;
            (dx, dy)
        };
        let dz = -box_.min[2];
        offsets.push((dx, dy, dz));
    }

    if !boxes.is_empty() {
        let mut mins = [f64::MAX, f64::MAX];
        let mut maxs = [f64::MIN, f64::MIN];
        for (i, box_) in boxes.iter().enumerate() {
            let (dx, dy, _) = offsets[i];
            mins[0] = mins[0].min(box_.min[0] + dx);
            mins[1] = mins[1].min(box_.min[1] + dy);
            maxs[0] = maxs[0].max(box_.max[0] + dx);
            maxs[1] = maxs[1].max(box_.max[1] + dy);
        }
        let mid = [(mins[0] + maxs[0]) / 2.0, (mins[1] + maxs[1]) / 2.0];
        for off in &mut offsets {
            off.0 -= mid[0];
            off.1 -= mid[1];
        }
    }

    for (p, (dx, dy, dz)) in pieces.iter().zip(offsets.iter()) {
        set_param(&format!("Prepa{}_X", p.n), *dx, "mm")?;
        set_param(&format!("Prepa{}_Y", p.n), *dy, "mm")?;
        set_param(&format!("Prepa{}_Z", p.n), *dz, "mm")?;
    }
    Ok(())
}

fn verify_z0(pieces: &[Piece]) -> Result<bool, PluginError> {
    let mut ok = true;
    for p in pieces {
        let zmin = bbox(&p.body)?.min[2];
        if zmin.abs() > 0.05 {
            ok = false;
        }
    }
    Ok(ok)
}

fn clear_prepa(_pieces: &[Piece]) -> Result<(), PluginError> {
    delete_prepa_features()?;
    let _ = run("document.metadata.remove", json!({"key": META}));
    Ok(())
}

fn delete_prepa_features() -> Result<(), PluginError> {
    let groups = find_prepa_groups().unwrap_or_default();
    if !groups.is_empty() {
        run("timeline.delete", json!({"groups": groups}))?;
    }
    let feats = find_prepa_feature_ids()?;
    if !feats.is_empty() {
        run("timeline.delete", json!({"features": feats}))?;
    }
    Ok(())
}

fn find_prepa_feature_ids() -> Result<Vec<Value>, PluginError> {
    let design = run(
        "document.inspect",
        json!({"timeline": "summary", "bodies": false, "measure": false}),
    )?;
    let mut ids = Vec::new();
    let list = design
        .get("timeline")
        .or_else(|| design.get("features"))
        .and_then(|v| v.as_array());
    if let Some(list) = list {
        for step in list {
            let Some(name) = step.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            if name.starts_with("Prépa ")
                || name.starts_with("À plat ")
                || name.starts_with("Plateau ")
            {
                if let Some(id) = step.get("id").or_else(|| step.get("feature")) {
                    ids.push(id.clone());
                }
            }
        }
    }
    Ok(ids)
}

fn restaurer(params: &str) -> Result<String, PluginError> {
    let parsed: Value = serde_json::from_str(params).unwrap_or(json!({}));
    if !flag(&parsed, "confirmer", true) {
        return Err(invalid("confirmer", "coche « Confirmer la restauration »"));
    }
    let pieces = load_pieces().unwrap_or_default();
    let feats = find_prepa_feature_ids()?;
    let groups = find_prepa_groups()?;
    if feats.is_empty() && groups.is_empty() && pieces.is_empty() {
        return Err(invalid("restaurer", "aucune prépa impression trouvée"));
    }
    // D'abord les features (libère les PrepaN_*), puis les paramètres.
    delete_prepa_features()?;
    let mut deleted_params = Vec::new();
    for p in &pieces {
        for name in param_names(p.n) {
            if !param_exists(&name) {
                continue;
            }
            run("parameters.change", json!({"delete": name}))?;
            deleted_params.push(name);
        }
    }
    let _ = run("document.metadata.remove", json!({"key": META}));
    Ok(json!({
        "restaure": true,
        "features_supprimees": feats,
        "groupes": groups,
        "parametres_supprimes": deleted_params,
    })
    .to_string())
}

fn find_prepa_groups() -> Result<Vec<Value>, PluginError> {
    if let Ok(meta) = run("document.metadata", json!({})) {
        if let Some(list) = meta
            .get("metadata")
            .and_then(|m| m.get(META))
            .and_then(|b| b.get("groups"))
            .and_then(|v| v.as_array())
        {
            if !list.is_empty() {
                return Ok(list.clone());
            }
        }
    }
    let design = run(
        "document.inspect",
        json!({"timeline": "summary", "bodies": false, "measure": false}),
    )?;
    let mut groups = Vec::new();
    if let Some(list) = design.get("groups").and_then(|v| v.as_array()) {
        for g in list {
            if g.get("name").and_then(|v| v.as_str()) == Some("Prépa impression") {
                if let Some(id) = g.get("id").or_else(|| g.get("group")) {
                    groups.push(id.clone());
                }
            }
        }
    }
    if let Some(list) = design.get("timeline").and_then(|v| v.as_array()) {
        for step in list {
            if step.get("name").and_then(|v| v.as_str()) == Some("Prépa impression")
                && step.get("kind").and_then(|v| v.as_str()) == Some("group")
            {
                if let Some(id) = step.get("id").or_else(|| step.get("group")) {
                    groups.push(id.clone());
                }
            }
        }
    }
    Ok(groups)
}

fn save_meta(group: Option<Value>, pieces: &[Piece]) -> Result<(), PluginError> {
    let meta = run("document.metadata", json!({}))?;
    let mut groups = meta
        .get("metadata")
        .and_then(|m| m.get(META))
        .and_then(|b| b.get("groups"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if let Some(gid) = group {
        if !groups.iter().any(|g| g == &gid) {
            groups.push(gid);
        }
    }
    let list: Vec<Value> = pieces
        .iter()
        .map(|p| json!({"corps": p.body, "body": p.body, "n": p.n}))
        .collect();
    run(
        "document.metadata.set",
        json!({"key": META, "value": {"version": 7, "groups": groups, "pieces": list}}),
    )?;
    Ok(())
}

fn load_pieces() -> Result<Vec<Piece>, PluginError> {
    let list = run("parameters.list", json!({"filter": "user"}))?;
    let mut pieces = Vec::new();
    if let Some(params) = list.get("parameters").and_then(|v| v.as_array()) {
        for p in params {
            let Some(name) = p.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(rest) = name.strip_prefix("Prepa") else {
                continue;
            };
            // Exactement PrepaN_X (pas HomeX / dX / …).
            let Some(num) = rest.strip_suffix("_X") else {
                continue;
            };
            if !num.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let Ok(n) = num.parse::<u32>() else {
                continue;
            };
            if n == 0 {
                continue;
            }
            let comment = p.get("comment").and_then(|v| v.as_str()).unwrap_or("");
            let body = comment
                .strip_prefix("Prépa ")
                .and_then(|s| s.split(" :").next())
                .unwrap_or("")
                .to_string();
            if !body.is_empty() {
                pieces.push(Piece { body, n });
            }
        }
    }
    pieces.sort_by_key(|p| p.n);
    Ok(pieces)
}

fn param_names(n: u32) -> Vec<String> {
    ["Rx", "Ry", "Rz", "X", "Y", "Z"]
        .iter()
        .map(|a| format!("Prepa{n}_{a}"))
        .collect()
}

fn add_param(name: &str, value: f64, unit: &str, comment: &str) -> Result<(), PluginError> {
    // Si le param existe déjà (aperçu précédent, recreer) : le met à jour, ne le delete pas
    // (un delete échoue tant qu'un move / une expression l'utilise).
    if param_exists(name) {
        return set_param(name, value, unit);
    }
    let expr = if unit == "deg" {
        format!("{} deg", decimal(value))
    } else {
        format!("{} mm", decimal(value))
    };
    run(
        "parameters.add",
        json!({"name": name, "expression": expr, "unit": unit, "comment": comment}),
    )?;
    Ok(())
}

fn param_exists(name: &str) -> bool {
    let Ok(list) = run("parameters.list", json!({"filter": "user"})) else {
        return false;
    };
    list.get("parameters")
        .and_then(|v| v.as_array())
        .map(|params| {
            params
                .iter()
                .any(|p| p.get("name").and_then(|v| v.as_str()) == Some(name))
        })
        .unwrap_or(false)
}

fn set_param(name: &str, value: f64, unit: &str) -> Result<(), PluginError> {
    let expr = if unit == "deg" {
        format!("{} deg", decimal(value))
    } else {
        format!("{} mm", decimal(value))
    };
    run("parameters.change", json!({"name": name, "expression": expr}))?;
    Ok(())
}

fn param_value(name: &str) -> Option<f64> {
    let list = run("parameters.list", json!({"filter": "user"})).ok()?;
    let params = list.get("parameters")?.as_array()?;
    for p in params {
        if p.get("name").and_then(|v| v.as_str()) == Some(name) {
            return p.get("value").and_then(|v| v.as_f64());
        }
    }
    None
}

/// Point sur une face plane quasi horizontale (|nz| ≥ 0.99), la plus grande.
/// Sinon None → on ne tente pas solid.align (échec = abort plugin).
fn horizontal_face_point(body: &str) -> Option<[f64; 3]> {
    let faces = run("model.faces", json!({"body": body})).ok()?;
    let list = faces.get("faces")?.as_array()?;
    let mut best: Option<(f64, [f64; 3])> = None;
    for face in list {
        let n = face_normal(face)?;
        let nz = n[2].abs();
        if nz < 0.99 {
            continue;
        }
        let p = face_point(face)?;
        let area = face.get("area").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let score = area * nz;
        if best.map(|(s, _)| score > s).unwrap_or(true) {
            best = Some((score, p));
        }
    }
    best.map(|(_, p)| p)
}

fn face_normal(face: &Value) -> Option<[f64; 3]> {
    let n = face.get("plane_normal")?;
    if let Some(arr) = n.as_array() {
        if arr.len() >= 3 {
            return Some([arr[0].as_f64()?, arr[1].as_f64()?, arr[2].as_f64()?]);
        }
    }
    Some([
        n.get("x")?.as_f64()?,
        n.get("y")?.as_f64()?,
        n.get("z")?.as_f64()?,
    ])
}

fn face_point(face: &Value) -> Option<[f64; 3]> {
    let p = face.get("point").or_else(|| face.get("centroid"))?;
    if let Some(arr) = p.as_array() {
        if arr.len() >= 3 {
            return Some([arr[0].as_f64()?, arr[1].as_f64()?, arr[2].as_f64()?]);
        }
    }
    Some([
        p.get("x")?.as_f64()?,
        p.get("y")?.as_f64()?,
        p.get("z")?.as_f64()?,
    ])
}

fn drop_to_bed(body: &str) -> Result<(), PluginError> {
    let box_ = bbox(body)?;
    if box_.min[2].abs() <= 1e-6 {
        return Ok(());
    }
    run(
        "solid.move",
        json!({
            "bodies": [body],
            "translate": [0.0, 0.0, -box_.min[2]],
            "name": format!("Plateau {body}"),
        }),
    )?;
    Ok(())
}

fn bbox(body: &str) -> Result<BBox, PluginError> {
    let measured = run("inspect.measure", json!({"bodies": [body]}))?;
    let entry = measured
        .get("bodies")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .find(|b| b.get("name").and_then(|v| v.as_str()) == Some(body))
        .or_else(|| {
            measured
                .get("bodies")
                .and_then(|v| v.as_array())
                .and_then(|a| a.first())
        })
        .ok_or_else(|| invalid("corps", format!("{body} : mesure impossible")))?;
    let box_ = entry
        .get("bbox")
        .ok_or_else(|| invalid("corps", format!("{body} : pas de bbox")))?;
    let min = vec3(box_.get("min")).ok_or_else(|| invalid("corps", "bbox.min"))?;
    let max = vec3(box_.get("max")).ok_or_else(|| invalid("corps", "bbox.max"))?;
    Ok(BBox { min, max })
}

fn bodies_from_selection(params: &Value) -> Result<Vec<String>, PluginError> {
    Ok(bodies_from_key(params.get("corps")))
}

fn extract_body_name(item: &Value) -> Option<String> {
    if let Some(name) = item.as_str() {
        return Some(name.to_string());
    }
    if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
        return Some(name.to_string());
    }
    if let Some(name) = item.get("body").and_then(|v| v.as_str()) {
        // Face/edge ref: body is the parent name; plain body ref uses "name".
        if item.get("type").and_then(|v| v.as_str()) == Some("body") || item.get("index").is_none()
        {
            return Some(name.to_string());
        }
        return Some(name.to_string());
    }
    // Serde externally tagged: {"Body":{"name":"…"}}
    if let Some(inner) = item.get("Body") {
        if let Some(name) = inner.get("name").and_then(|v| v.as_str()) {
            return Some(name.to_string());
        }
    }
    None
}

fn timeline_ids() -> Result<Vec<Value>, PluginError> {
    let design = run(
        "document.inspect",
        json!({"timeline": "summary", "bodies": false, "measure": false}),
    )?;
    let mut ids = Vec::new();
    let lists = [
        design.get("timeline").and_then(|v| v.as_array()),
        design.get("features").and_then(|v| v.as_array()),
    ];
    for list in lists.into_iter().flatten() {
        for step in list {
            if let Some(id) = step.get("id").or_else(|| step.get("feature")) {
                ids.push(id.clone());
            }
        }
    }
    Ok(ids)
}

fn is_preview() -> bool {
    commands::run("plugin.preview", "{}")
        .ok()
        .and_then(|reply| serde_json::from_str::<Value>(&reply).ok())
        .and_then(|value| value.get("preview").and_then(|flag| flag.as_bool()))
        .unwrap_or(false)
}

fn flag(params: &Value, key: &str, default: bool) -> bool {
    params.get(key).and_then(|v| v.as_bool()).unwrap_or(default)
}

fn number(params: &Value, key: &str, default: f64) -> Result<f64, PluginError> {
    Ok(number_opt(params, key).unwrap_or(default))
}

fn number_opt(params: &Value, key: &str) -> Option<f64> {
    let v = params.get(key)?;
    if v.is_null() {
        return None;
    }
    v.as_f64()
        .or_else(|| v.as_i64().map(|n| n as f64))
        .or_else(|| v.as_u64().map(|n| n as f64))
}

fn vec3(value: Option<&Value>) -> Option<V> {
    let value = value?;
    if let Some(arr) = value.as_array() {
        if arr.len() >= 3 {
            return Some([arr[0].as_f64()?, arr[1].as_f64()?, arr[2].as_f64()?]);
        }
    }
    Some([
        value.get("x")?.as_f64()?,
        value.get("y")?.as_f64()?,
        value.get("z")?.as_f64()?,
    ])
}

fn decimal(x: f64) -> String {
    let text = format!("{:.9}", if x.abs() < 1e-12 { 0.0 } else { x });
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn run(command: &str, args: Value) -> Result<Value, PluginError> {
    match commands::run(command, &args.to_string()) {
        Ok(reply) => Ok(serde_json::from_str(&reply).unwrap_or(Value::String(reply))),
        Err(PluginError::CommandFailed(failure)) => Err(invalid(
            command,
            format!("{} : {}", failure.command, failure.reason),
        )),
        Err(PluginError::PermissionDenied(reason)) => Err(invalid(command, reason)),
        Err(other) => Err(other),
    }
}

fn invalid(field: &str, reason: impl ToString) -> PluginError {
    PluginError::InvalidInput(FieldFailure {
        field: field.into(),
        reason: reason.to_string(),
    })
}

export!(Plugin);
