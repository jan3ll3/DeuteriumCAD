//! ASSEMBLE: components, joints (and as-built joints), joint origins, rigid
//! groups, driving joints, motion links, contact and motion studies.

use super::*;
use cad_doc::{Contact, GeomRef, JointFeature, JointOriginFeature, JointType, MotionLink};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    let depth = s.document.undo_depth();
    let r = dispatch(s, name, args);
    // A command that fails changes nothing (a joint whose geometry fails
    // stays in the timeline, as every feature does, to be edited).
    if r.is_err()
        && !matches!(
            name,
            "assemble.joint" | "assemble.as_built_joint" | "assemble.joint_origin"
        )
        && s.document.undo_depth() > depth
    {
        s.document.rollback_to(depth);
        s.regenerate();
    }
    r
}

fn dispatch(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    match name {
        "component.create" => create(s, args),
        "component.list" => Ok(list(s)),
        "component.activate" => activate(s, args),
        "component.edit" => edit_component(s, args),
        "component.delete" => {
            let id = component_req(s, args)?;
            s.document
                .delete_component(id)
                .map_err(|e| ApiError::InvalidParam(e.to_string()))?;
            s.regenerate();
            Ok(list(s))
        }
        "assemble.joint" | "assemble.as_built_joint" => joint(s, name, args),
        "assemble.joint_origin" => joint_origin(s, args),
        "assemble.rigid_group" => rigid_group(s, args),
        "assemble.drive" => drive(s, args),
        "assemble.motion_link" => motion_link(s, args),
        "assemble.contact" => contact(s, args),
        "assemble.motion_study" => motion_study(s, args),
        other => Err(ApiError::UnknownCommand(other.to_string())),
    }
}

// ----- components -----

/// A component id from `component` (id or name).
fn component_of_value(s: &Session, v: &Value) -> ApiResult<u32> {
    let found = match v {
        Value::Number(n) => n
            .as_u64()
            .and_then(|n| s.document.component(n as u32))
            .map(|c| c.id),
        Value::String(t) => s
            .document
            .components()
            .iter()
            .find(|c| c.name == *t || c.id.to_string() == *t)
            .map(|c| c.id),
        _ => None,
    };
    found.ok_or_else(|| ApiError::InvalidParam(format!("no component {v}")))
}

/// `component`, else the component of the first selected body.
fn component_req(s: &Session, args: &Value) -> ApiResult<u32> {
    if let Some(v) = get(args, "component") {
        return component_of_value(s, v);
    }
    s.selection
        .bodies
        .iter()
        .chain(s.selection.faces.iter().map(|f| &f.body))
        .find_map(|b| s.document.component_of(*b).map(|c| c.id))
        .ok_or_else(|| ApiError::InvalidParam("'component': which component".into()))
}

fn component_json(c: &cad_doc::Component, active: Option<u32>, bodies: &[BodyId]) -> Value {
    json!({
        "id": c.id,
        "name": c.name,
        "grounded": c.grounded,
        "active": active == Some(c.id),
        "bodies": bodies.iter().map(|b| body_id_to_string(*b)).collect::<Vec<_>>(),
    })
}

fn one_json(s: &Session, id: u32) -> Value {
    let c = s.document.component(id).expect("exists");
    let bodies = s.document.component_bodies(id);
    component_json(c, s.document.def().active_component, &bodies)
}

fn list(s: &Session) -> Value {
    let by = s.document.bodies_by_component();
    let active = s.document.def().active_component;
    let comps: Vec<Value> = s
        .document
        .components()
        .iter()
        .map(|c| component_json(c, active, by.get(&c.id).map_or(&[][..], |v| v)))
        .collect();
    json!({"components": comps, "active": active})
}

/// Bodies that exist (a component holds only real bodies).
fn existing_bodies(s: &Session, bodies: &[BodyId]) -> ApiResult<()> {
    match bodies.iter().find(|b| s.document.body(**b).is_none()) {
        Some(b) => Err(ApiError::InvalidParam(format!(
            "body {} does not exist",
            body_id_to_string(*b)
        ))),
        None => Ok(()),
    }
}

/// A component name: not empty, not another component's.
fn check_name(s: &Session, name: &str, except: Option<u32>) -> ApiResult<()> {
    if name.trim().is_empty() {
        return Err(ApiError::InvalidParam("a component needs a name".into()));
    }
    if s.document
        .components()
        .iter()
        .any(|c| c.name == name && Some(c.id) != except)
    {
        return Err(ApiError::InvalidParam(format!(
            "a component is already called '{name}'"
        )));
    }
    Ok(())
}

/// `component.create`: from `bodies` (default: the selected bodies), or
/// empty and active.
fn create(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let bodies = match get(args, "bodies") {
        Some(_) => bodies_opt(args, "bodies")?,
        None => s.selection.bodies_or_owners(),
    };
    existing_bodies(s, &bodies)?;
    let name = str_opt(args, "name")?;
    if let Some(n) = name {
        check_name(s, n, None)?;
    }
    let id = s.document.create_component(name, &bodies);
    s.regenerate();
    Ok(json!({"component": one_json(s, id)}))
}

fn activate(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let id = match get(args, "component") {
        None => None,
        Some(v) => Some(component_of_value(s, v)?),
    };
    s.document
        .set_active_component(id)
        .map_err(|e| ApiError::InvalidParam(e.to_string()))?;
    s.revision += 1;
    Ok(list(s))
}

fn edit_component(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let id = component_req(s, args)?;
    let name = str_opt(args, "name")?.map(str::to_string);
    if let Some(n) = &name {
        check_name(s, n, Some(id))?;
    }
    let grounded = match get(args, "grounded") {
        Some(_) => Some(bool_opt(args, "grounded", false)?),
        None => None,
    };
    let add = bodies_opt(args, "add_bodies")?;
    let remove = bodies_opt(args, "remove_bodies")?;
    existing_bodies(s, &add)?;
    s.document
        .edit_component(id, |c| {
            if let Some(n) = name {
                c.name = n;
            }
            if let Some(g) = grounded {
                c.grounded = g;
            }
            for b in add {
                if !c.bodies.contains(&b) {
                    c.bodies.push(b);
                }
            }
        })
        .map_err(|e| ApiError::InvalidParam(e.to_string()))?;
    if !remove.is_empty() {
        s.document
            .remove_from_component(id, &remove)
            .map_err(|e| ApiError::InvalidParam(e.to_string()))?;
    }
    s.regenerate();
    Ok(json!({"component": one_json(s, id)}))
}

// ----- joints -----

fn joint_type(t: &str) -> ApiResult<JointType> {
    use cad_model::joint::JointKind as K;
    Ok(match K::from_name(t) {
        Some(K::Rigid) => JointType::Rigid,
        Some(K::Revolute) => JointType::Revolute,
        Some(K::Slider) => JointType::Slider,
        Some(K::Cylindrical) => JointType::Cylindrical,
        Some(K::PinSlot) => JointType::PinSlot,
        Some(K::Planar) => JointType::Planar,
        Some(K::Ball) => JointType::Ball,
        None => {
            return Err(ApiError::InvalidParam(format!(
                "unknown joint type '{t}' (rigid | revolute | slider | cylindrical | pin_slot | \
                 planar | ball)"
            )));
        }
    })
}

/// The command name of a joint type.
pub(super) fn type_name(t: JointType) -> &'static str {
    match t {
        JointType::Rigid => "rigid",
        JointType::Revolute => "revolute",
        JointType::Slider => "slider",
        JointType::Cylindrical => "cylindrical",
        JointType::PinSlot => "pin_slot",
        JointType::Planar => "planar",
        JointType::Ball => "ball",
    }
}

/// Is the main value of a joint of this type a distance (else an angle)?
pub(super) fn slides(t: JointType) -> bool {
    matches!(t, JointType::Slider | JointType::Planar)
}

/// The body a geometry reference lies on (a Joint Origin: the body under
/// it).
fn body_of(s: &Session, g: &GeomRef) -> Option<BodyId> {
    if let GeomRef::Construction(id) = g
        && let Some(cad_doc::FeatureKind::JointOrigin(o)) = s.document.feature(*id).map(|f| &f.kind)
    {
        return o.at.body_dep().map(|b| b.0);
    }
    g.body_dep().map(|b| b.0)
}

/// The bodies a joint on component `comp` (or the lone `body`) moves,
/// where it goes in the timeline.
fn moving_of(s: &Session, comp: Option<u32>, body: Option<BodyId>) -> Vec<BodyRef> {
    match comp {
        Some(c) => s.document.joint_bodies(c, s.document.def().active_count()),
        None => body.map(BodyRef).into_iter().collect(),
    }
}

/// `assemble.joint`: `origin` (on the component to move) onto `target`;
/// `assemble.as_built_joint`: the component (`component`, else the one of
/// the first selected body) about `target`, staying where it is.
fn joint(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    let as_built = name == "assemble.as_built_joint";
    let target = match get(args, "target") {
        Some(v) => construct::geom_of(s, v)?,
        None => {
            return Err(ApiError::InvalidParam(
                "'target': the joint origin to join to".into(),
            ));
        }
    };
    let origin = match (get(args, "origin"), as_built) {
        (Some(v), false) => Some(construct::geom_of(s, v)?),
        (None, false) => {
            return Err(ApiError::InvalidParam(
                "'origin': the joint origin on the component to move".into(),
            ));
        }
        (_, true) => None,
    };
    // The moving component: given, else the origin's (as built: the
    // selection's).
    let origin_body = origin.as_ref().and_then(|g| body_of(s, g));
    let component = match get(args, "component") {
        Some(v) => Some(component_of_value(s, v)?),
        None => match (as_built, origin_body) {
            (false, Some(b)) => s.document.component_of(b).map(|c| c.id),
            (false, None) => None,
            (true, _) => Some(component_req(s, args)?),
        },
    };
    if let Some(c) = component {
        // Neither it nor a component rigidly grouped with it is grounded.
        let at = s.document.def().active_count();
        if let Some(g) = s
            .document
            .rigid_partners(c, at)
            .into_iter()
            .filter_map(|k| s.document.component(k))
            .find(|k| k.grounded)
        {
            return Err(ApiError::InvalidParam(format!(
                "{} is grounded: pick the origin on the component to move first",
                g.name
            )));
        }
    }
    let moving = moving_of(s, component, origin_body);
    if moving.is_empty() {
        return Err(ApiError::InvalidParam(
            "the joint origin must be on a body of the component to move (a construction \
             origin moves nothing)"
                .into(),
        ));
    }
    if let Some(t) = body_of(s, &target)
        && moving.iter().any(|b| b.0 == t)
    {
        return Err(ApiError::InvalidParam(
            "both origins are on the component that moves: pick the target on another component"
                .into(),
        ));
    }
    let mut j = JointFeature {
        kind: joint_type(str_opt(args, "type")?.unwrap_or(if as_built {
            "revolute"
        } else {
            "rigid"
        }))?,
        component,
        moving,
        origin,
        target,
        angle: "0 deg".into(),
        angle2: "0 deg".into(),
        slide: "0 mm".into(),
        slide2: "0 mm".into(),
        offset: "0 mm".into(),
        flip: false,
        as_built,
        limits: None,
        link: None,
    };
    joint_edit(&mut j, &(None, None), args)?;
    let id = s.document.add_feature(None, cad_doc::FeatureKind::Joint(j));
    finish_feature(s, id)
}

/// The new origin and target in `feature.edit` changes of a joint.
pub(super) fn joint_refs(
    s: &Session,
    changes: &Value,
) -> ApiResult<(Option<GeomRef>, Option<GeomRef>)> {
    Ok((
        get(changes, "origin")
            .map(|v| construct::geom_of(s, v))
            .transpose()?,
        get(changes, "target")
            .map(|v| construct::geom_of(s, v))
            .transpose()?,
    ))
}

/// Applies the value keys of a joint (also for `feature.edit`), and the
/// origin and target parsed by [`joint_refs`].
pub(super) fn joint_edit(
    j: &mut JointFeature,
    refs: &(Option<GeomRef>, Option<GeomRef>),
    args: &Value,
) -> ApiResult<()> {
    if let Some(t) = str_opt(args, "type")? {
        j.kind = joint_type(t)?;
    }
    for (key, slot) in [
        ("angle", &mut j.angle),
        ("angle2", &mut j.angle2),
        ("slide", &mut j.slide),
        ("slide2", &mut j.slide2),
        ("offset", &mut j.offset),
    ] {
        if let Some(e) = expr_opt(args, key)? {
            *slot = e;
        }
    }
    j.flip = bool_opt(args, "flip", j.flip)?;
    match args.get("limits") {
        None => {}
        Some(Value::Null) => j.limits = None,
        Some(Value::Array(a)) if a.len() == 2 => {
            j.limits = Some([expr_of(&a[0], "limits")?, expr_of(&a[1], "limits")?]);
        }
        // Typed in a dialog: "min, max", or nothing for none.
        Some(Value::String(t)) if t.trim().is_empty() => j.limits = None,
        Some(Value::String(t)) => match t.split_once(',') {
            Some((a, b)) if !a.trim().is_empty() && !b.trim().is_empty() => {
                j.limits = Some([a.trim().to_string(), b.trim().to_string()]);
            }
            _ => {
                return Err(ApiError::InvalidParam(
                    "'limits' is \"min, max\" (or empty)".into(),
                ));
            }
        },
        Some(_) => {
            return Err(ApiError::InvalidParam(
                "'limits' is [min, max] (or null)".into(),
            ));
        }
    }
    if let Some(o) = &refs.0
        && !j.as_built
    {
        j.origin = Some(o.clone());
    }
    if let Some(t) = &refs.1 {
        j.target = t.clone();
    }
    Ok(())
}

/// `assemble.joint_origin`.
fn joint_origin(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let at = match get(args, "at") {
        Some(v) => construct::geom_of(s, v)?,
        None => match (s.selection.faces.first(), s.selection.edges.first()) {
            (Some(f), _) => GeomRef::Face {
                body: BodyRef(f.body),
                name: f.name,
            },
            (None, Some(e)) => GeomRef::Edge {
                body: BodyRef(e.body),
                name: e.name,
            },
            (None, None) => {
                return Err(ApiError::InvalidParam(
                    "'at': the face, edge, vertex or point for the origin".into(),
                ));
            }
        },
    };
    let mut o = JointOriginFeature {
        at,
        offset: "0 mm".into(),
        angle: "0 deg".into(),
        flip: false,
    };
    joint_origin_edit(&mut o, args)?;
    let id = s
        .document
        .add_feature(None, cad_doc::FeatureKind::JointOrigin(o));
    finish_feature(s, id)
}

/// Applies the keys of a joint origin.
pub(super) fn joint_origin_edit(o: &mut JointOriginFeature, args: &Value) -> ApiResult<()> {
    if let Some(e) = expr_opt(args, "offset")? {
        o.offset = e;
    }
    if let Some(e) = expr_opt(args, "angle")? {
        o.angle = e;
    }
    o.flip = bool_opt(args, "flip", o.flip)?;
    Ok(())
}

/// The distinct components of the selected bodies, in order.
fn selected_components(s: &Session) -> Vec<u32> {
    let mut c: Vec<u32> = Vec::new();
    for b in &s.selection.bodies_or_owners() {
        if let Some(k) = s.document.component_of(*b)
            && !c.contains(&k.id)
        {
            c.push(k.id);
        }
    }
    c
}

/// `assemble.rigid_group`: `components` (default: those of the selected
/// bodies) move together.
fn rigid_group(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let comps: Vec<u32> = match get(args, "components") {
        Some(Value::Array(a)) => {
            let mut v: Vec<u32> = Vec::new();
            for c in a {
                let id = component_of_value(s, c)?;
                if !v.contains(&id) {
                    v.push(id);
                }
            }
            v
        }
        Some(_) => {
            return Err(ApiError::InvalidParam(
                "'components' is a list of component ids or names".into(),
            ));
        }
        None => selected_components(s),
    };
    if comps.len() < 2 {
        return Err(ApiError::InvalidParam(
            "a rigid group needs two or more components".into(),
        ));
    }
    let id = s.document.add_feature(
        None,
        cad_doc::FeatureKind::RigidGroup(cad_doc::RigidGroupFeature { components: comps }),
    );
    s.document.refresh_joints();
    finish_feature(s, id)
}

// ----- driving -----

/// The joint `joint` (id), else the selected joint.
fn joint_req(s: &Session, args: &Value) -> ApiResult<FeatureId> {
    let id = match feature_opt(args, "joint")? {
        Some(f) => f,
        None => s
            .selection
            .features
            .iter()
            .copied()
            .find(|f| {
                matches!(
                    s.document.feature(*f).map(|f| &f.kind),
                    Some(cad_doc::FeatureKind::Joint(_))
                )
            })
            .ok_or_else(|| ApiError::InvalidParam("'joint': which joint".into()))?,
    };
    match s.document.feature(id).map(|f| &f.kind) {
        Some(cad_doc::FeatureKind::Joint(_)) => Ok(id),
        _ => Err(ApiError::InvalidParam(format!(
            "feature {} is not a joint",
            id.0
        ))),
    }
}

/// A joint that can be driven: it moves, it is not frozen and it does not
/// follow another joint.
fn drivable(s: &Session, id: FeatureId) -> ApiResult<JointFeature> {
    not_frozen(s, id)?;
    let f = s.document.feature(id).expect("checked");
    let cad_doc::FeatureKind::Joint(j) = &f.kind else {
        unreachable!("checked");
    };
    if primary_key(j.kind).is_none() {
        return Err(ApiError::InvalidParam(format!(
            "{} is rigid: a rigid joint does not move",
            f.name
        )));
    }
    if let Some(l) = &j.link {
        let lead = s
            .document
            .feature(l.joint)
            .map_or_else(|| format!("feature {}", l.joint.0), |g| g.name.clone());
        return Err(ApiError::InvalidParam(format!(
            "{} follows {lead} (motion link): drive {lead}, or remove the link",
            f.name
        )));
    }
    Ok(j.clone())
}

/// The key of a joint's main value and its unit name.
fn primary_key(t: JointType) -> Option<&'static str> {
    use cad_model::joint::{JointKind, Primary};
    let k = JointKind::from_name(type_name(t))?;
    match k.primary() {
        Primary::Angle => Some("angle"),
        Primary::Slide => Some("slide"),
        Primary::None => None,
    }
}

/// Sets a joint's main value expression: one undo step with `snapshot`,
/// else a preview change that records none.
fn set_primary(s: &mut Session, id: FeatureId, value: &str, snapshot: bool) -> ApiResult<()> {
    let set = |f: &mut cad_doc::Feature| {
        if let cad_doc::FeatureKind::Joint(j) = &mut f.kind {
            match primary_key(j.kind) {
                Some("angle") => j.angle = value.to_string(),
                Some(_) => j.slide = value.to_string(),
                None => {}
            }
        }
    };
    let r = if snapshot {
        s.document.edit_feature(id, set)
    } else {
        s.document.edit_feature_no_snapshot(id, set)
    };
    r.map_err(|e| ApiError::InvalidParam(e.to_string()))
}

/// The joint's main value now (radians or millimetres).
fn value_now(s: &Session, id: FeatureId) -> f64 {
    s.document
        .result(id)
        .and_then(|r| {
            r.metrics
                .iter()
                .find(|(k, _)| k == "value")
                .map(|(_, v)| *v)
        })
        .unwrap_or(0.0)
}

/// Is the joint held at one of its limits?
fn held_at_limit(s: &Session, id: FeatureId) -> bool {
    s.document
        .result(id)
        .is_some_and(|r| r.messages.iter().any(|m| m.contains("limit")))
}

/// The value expression of `x` (radians or millimetres) in the joint's
/// unit.
fn unit_text(slide: bool, x: f64) -> String {
    if slide {
        format!("{x} mm")
    } else {
        format!("{} deg", x.to_degrees())
    }
}

/// Contact while joints move: which bodies stop each other (Enable All
/// Contact: those of any two components; Enable Contact Sets: those of two
/// components of the same set), checked only where something moved.
struct ContactCheck {
    /// The bodies of the contact components and their component.
    bodies: Vec<(BodyId, u32)>,
    /// The component pairs that stop each other (all: any two).
    pairs: Option<HashSet<(u32, u32)>>,
    /// The bodies as they were where the motion started.
    start: HashMap<BodyId, Arc<cad_brep::Body>>,
    /// Pairs found already overlapping where the motion started: they do
    /// not stop it (they could never move apart otherwise).
    start_overlap: HashMap<(BodyId, BodyId), bool>,
}

impl ContactCheck {
    /// Contact as the document sets it, `None` when off.
    fn new(s: &Session) -> Option<Self> {
        let (comps, pairs): (Vec<u32>, Option<HashSet<(u32, u32)>>) =
            match &s.document.def().contact {
                None => return None,
                Some(Contact::All) => {
                    (s.document.components().iter().map(|c| c.id).collect(), None)
                }
                Some(Contact::Sets(sets)) => {
                    let mut comps: Vec<u32> = sets.iter().flatten().copied().collect();
                    comps.sort_unstable();
                    comps.dedup();
                    let mut pairs = HashSet::new();
                    for set in sets {
                        for &a in set {
                            for &b in set {
                                if a < b {
                                    pairs.insert((a, b));
                                }
                            }
                        }
                    }
                    (comps, Some(pairs))
                }
            };
        let map = s.document.component_map();
        let bodies: Vec<(BodyId, u32)> = s
            .document
            .bodies()
            .keys()
            .filter_map(|b| map.get(b).map(|c| (*b, *c)))
            .filter(|(_, c)| comps.contains(c))
            .collect();
        if bodies.is_empty() {
            return None;
        }
        let start = bodies
            .iter()
            .filter_map(|(b, _)| s.document.bodies().get(b).map(|x| (*b, x.clone())))
            .collect();
        Some(Self {
            bodies,
            pairs,
            start,
            start_overlap: HashMap::new(),
        })
    }

    fn stops(&self, a: u32, b: u32) -> bool {
        a != b
            && self
                .pairs
                .as_ref()
                .is_none_or(|p| p.contains(&(a.min(b), a.max(b))))
    }

    /// Do moved contact bodies overlap bodies they stop? Pairs that
    /// overlapped where the motion started are left out.
    fn hit(&mut self, s: &Session) -> bool {
        let doc = &s.document;
        let now: Vec<(BodyId, u32, Arc<cad_brep::Body>, bool)> = self
            .bodies
            .iter()
            .filter_map(|(b, c)| {
                let x = doc.bodies().get(b)?.clone();
                let moved = self.start.get(b).is_none_or(|s0| !Arc::ptr_eq(s0, &x));
                Some((*b, *c, x, moved))
            })
            .collect();
        let mut pairs: Vec<(usize, usize)> = Vec::new();
        for (i, a) in now.iter().enumerate() {
            if !a.3 {
                continue;
            }
            for (k, b) in now.iter().enumerate() {
                // Each pair once: a moved body with a still one, or two
                // moved bodies in order.
                if (b.3 && k <= i) || !self.stops(a.1, b.1) {
                    continue;
                }
                let (x, y) = (a.2.bbox(), b.2.bbox());
                if x.intersects(&y, 0.0) {
                    pairs.push((i, k));
                }
            }
        }
        if pairs.is_empty() {
            return false;
        }
        let bodies: Vec<(&cad_brep::Body, &cad_brep::Body)> = pairs
            .iter()
            .map(|&(i, k)| (&*now[i].2, &*now[k].2))
            .collect();
        let hits = cad_model::joint::overlaps(&bodies);
        // An overlap stops the motion unless the pair overlapped already.
        for (&(i, k), hit) in pairs.iter().zip(hits) {
            if !hit {
                continue;
            }
            let key = (now[i].0.min(now[k].0), now[i].0.max(now[k].0));
            let before = *self.start_overlap.entry(key).or_insert_with(|| {
                match (self.start.get(&key.0), self.start.get(&key.1)) {
                    (Some(a), Some(b)) => cad_model::joint::bodies_overlap(a, b),
                    _ => false,
                }
            });
            if !before {
                return true;
            }
        }
        false
    }
}

/// A value expression in the joint's unit from a number (degrees or
/// millimetres) or an expression.
fn value_expr(t: JointType, v: &Value) -> ApiResult<String> {
    match v {
        Value::Number(n) => {
            let x = n.as_f64().unwrap_or(0.0);
            Ok(if primary_key(t) == Some("angle") {
                format!("{x} deg")
            } else {
                format!("{x} mm")
            })
        }
        other => expr_of(other, "value"),
    }
}

/// The message of a joint that failed.
fn failure(s: &Session, id: FeatureId) -> ApiError {
    let f = s.document.feature(id);
    let msg = s
        .document
        .result(id)
        .and_then(|r| r.messages.first().cloned())
        .unwrap_or_default();
    ApiError::InvalidParam(format!(
        "{}: {msg}",
        f.map_or("the joint", |f| f.name.as_str())
    ))
}

/// `assemble.drive`: sets the joint's main value; with contact on, the
/// motion stops where contact components would overlap. One undo step.
fn drive(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let id = joint_req(s, args)?;
    let j = drivable(s, id)?;
    let target = match get(args, "value") {
        Some(v) => value_expr(j.kind, v)?,
        None => return Err(ApiError::InvalidParam("'value': where to drive to".into())),
    };
    let slide = slides(j.kind);
    let mut contact = ContactCheck::new(s);
    let start = value_now(s, id);
    set_primary(s, id, &target, true)?;
    s.regenerate();
    if s.document.status(id) == FeatureStatus::Error {
        return Err(failure(s, id));
    }
    // A limit holds the joint: it stops there.
    let mut held = held_at_limit(s, id);
    if held {
        let at = value_now(s, id);
        set_primary(s, id, &unit_text(slide, at), false)?;
        s.regenerate();
    }
    let end = value_now(s, id);
    let mut stopped = false;
    if let Some(check) = &mut contact
        && end != start
    {
        // Along the way in steps (a thin part is not jumped over), then
        // halving to where contact starts.
        let mut probe = |s: &mut Session, x: f64| -> ApiResult<bool> {
            set_primary(s, id, &unit_text(slide, x), false)?;
            s.regenerate();
            Ok(check.hit(s))
        };
        const STEPS: usize = 32;
        let mut good = start;
        let mut bad = None;
        for k in 1..=STEPS {
            let x = start + (end - start) * k as f64 / STEPS as f64;
            if probe(s, x)? {
                bad = Some(x);
                break;
            }
            good = x;
        }
        if let Some(mut b) = bad {
            for _ in 0..12 {
                let mid = 0.5 * (good + b);
                if probe(s, mid)? {
                    b = mid;
                } else {
                    good = mid;
                }
            }
            set_primary(s, id, &unit_text(slide, good), false)?;
            stopped = true;
            held = false;
        } else if !held {
            set_primary(s, id, &target, false)?;
        } else {
            set_primary(s, id, &unit_text(slide, end), false)?;
        }
        s.regenerate();
    }
    let mut out = finish_feature(s, id)?;
    out["stopped_by_contact"] = json!(stopped);
    out["held_at_limit"] = json!(held);
    out["value"] = json!(value_now(s, id));
    out["unit"] = json!(if slide { "mm" } else { "rad" });
    Ok(out)
}

/// `assemble.motion_link`: `joint`'s main value follows `lead`'s: `to` for
/// every `from`; `lead` null removes the link.
fn motion_link(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let id = joint_req(s, args)?;
    not_frozen(s, id)?;
    if matches!(args.get("lead"), Some(Value::Null)) {
        s.document
            .edit_feature(id, |f| {
                if let cad_doc::FeatureKind::Joint(j) = &mut f.kind {
                    j.link = None;
                }
            })
            .map_err(|e| ApiError::InvalidParam(e.to_string()))?;
        return finish_feature(s, id);
    }
    let lead = feature_opt(args, "lead")?
        .ok_or_else(|| ApiError::InvalidParam("'lead': the joint that leads".into()))?;
    if lead == id {
        return Err(ApiError::InvalidParam(
            "a joint cannot follow itself".into(),
        ));
    }
    let lead_kind = match s.document.feature(lead).map(|f| &f.kind) {
        Some(cad_doc::FeatureKind::Joint(l)) => l.kind,
        _ => {
            return Err(ApiError::InvalidParam(format!(
                "feature {} is not a joint",
                lead.0
            )));
        }
    };
    let (li, ji) = (
        s.document.def().index_of(lead).unwrap_or(0),
        s.document.def().index_of(id).unwrap_or(0),
    );
    if li > ji {
        return Err(ApiError::InvalidParam(
            "the leading joint must come first in the timeline".into(),
        ));
    }
    let Some(cad_doc::FeatureKind::Joint(j)) = s.document.feature(id).map(|f| &f.kind) else {
        unreachable!("checked");
    };
    if primary_key(lead_kind).is_none() || primary_key(j.kind).is_none() {
        return Err(ApiError::InvalidParam(
            "rigid joints do not move: link joints that do".into(),
        ));
    }
    let from = value_expr(
        lead_kind,
        get(args, "from").unwrap_or(&json!(if primary_key(lead_kind) == Some("angle") {
            360.0
        } else {
            10.0
        })),
    )?;
    let to = value_expr(
        j.kind,
        get(args, "to").ok_or_else(|| {
            ApiError::InvalidParam("'to': this joint's value for the lead's 'from'".into())
        })?,
    )?;
    s.document
        .edit_feature(id, |f| {
            if let cad_doc::FeatureKind::Joint(j) = &mut f.kind {
                j.link = Some(MotionLink {
                    joint: lead,
                    from,
                    to,
                });
            }
        })
        .map_err(|e| ApiError::InvalidParam(e.to_string()))?;
    s.regenerate();
    if s.document.status(id) == FeatureStatus::Error {
        return Err(failure(s, id));
    }
    finish_feature(s, id)
}

/// `assemble.contact`: `mode` off | all | sets (with `sets`, lists of
/// components).
fn contact(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let mode = str_opt(args, "mode")?.unwrap_or("sets");
    let c = match mode {
        "off" => None,
        "all" => Some(Contact::All),
        "sets" => {
            let sets: Vec<Vec<u32>> = match get(args, "sets") {
                Some(Value::Array(a)) => {
                    let mut sets = Vec::new();
                    for set in a {
                        let Value::Array(m) = set else {
                            return Err(ApiError::InvalidParam(
                                "'sets' is a list of lists of components".into(),
                            ));
                        };
                        let mut v: Vec<u32> = Vec::new();
                        for x in m {
                            let id = component_of_value(s, x)?;
                            if !v.contains(&id) {
                                v.push(id);
                            }
                        }
                        sets.push(v);
                    }
                    sets
                }
                // The components of the selected bodies form one set.
                None => vec![selected_components(s)],
                Some(_) => {
                    return Err(ApiError::InvalidParam(
                        "'sets' is a list of lists of components".into(),
                    ));
                }
            };
            if sets.is_empty() || sets.iter().any(|v| v.len() < 2) {
                return Err(ApiError::InvalidParam(
                    "a contact set needs two or more components (select their bodies or pass \
                     'sets')"
                        .into(),
                ));
            }
            Some(Contact::Sets(sets))
        }
        m => {
            return Err(ApiError::InvalidParam(format!(
                "unknown mode '{m}' (off | all | sets)"
            )));
        }
    };
    s.document.set_contact(c);
    s.revision += 1;
    Ok(json!({"contact": serde_json::to_value(&s.document.def().contact).unwrap_or(Value::Null)}))
}

/// `assemble.motion_study`: the joint driven from `from` to `to` in
/// `steps`; each step's value, the value the joint takes (limits hold it)
/// and whether contact components overlap. The design is left as it was,
/// with no undo step.
fn motion_study(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let id = joint_req(s, args)?;
    let j = drivable(s, id)?;
    let slide = slides(j.kind);
    let num = |key: &str, d: f64| -> ApiResult<f64> { Ok(f64_opt(args, key)?.unwrap_or(d)) };
    let (from, to) = (
        num("from", 0.0)?,
        num("to", if slide { 10.0 } else { 360.0 })?,
    );
    let steps = (num("steps", 12.0)?.round().max(1.0) as usize).min(360);
    let mut check = ContactCheck::new(s);
    let original = s.document.feature(id).expect("checked").kind.clone();
    let mut samples = Vec::with_capacity(steps + 1);
    for k in 0..=steps {
        let x = from + (to - from) * k as f64 / steps as f64;
        let e = if slide {
            format!("{x} mm")
        } else {
            format!("{x} deg")
        };
        set_primary(s, id, &e, false)?;
        s.regenerate();
        let ok = s.document.status(id) != FeatureStatus::Error;
        let actual = value_now(s, id);
        let contact = ok && check.as_mut().is_some_and(|c| c.hit(s));
        samples.push(json!({
            "value": x,
            "actual": if slide { actual } else { actual.to_degrees() },
            "held": ok && held_at_limit(s, id),
            "ok": ok,
            "contact": contact,
        }));
    }
    let _ = s
        .document
        .edit_feature_no_snapshot(id, |f| f.kind = original);
    s.regenerate();
    Ok(json!({"joint": id.0, "unit": if slide { "mm" } else { "deg" }, "steps": samples}))
}
