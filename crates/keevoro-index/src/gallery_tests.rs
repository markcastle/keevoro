use crate::gallery::*;
use crate::{build_index, AlbumInput, Index, ItemInput, Rendition};
use keevoro_core::{DateGuess, DateSource, MediaKind, PartialDate};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

fn item(id: &str, path: &str, kind: MediaKind, taken: Option<(&str, DateSource)>) -> ItemInput {
    ItemInput {
        id: id.to_string(),
        kind,
        path: path.to_string(),
        date: taken.map(|(d, source)| DateGuess {
            date: PartialDate::parse(d).unwrap(),
            source,
        }),
        width: Some(4032),
        height: Some(3024),
        bytes: 2_483_312,
        mime: "image/jpeg".into(),
        blurhash: Some("LKO2?U%2Tw=w]~RBVZRi};RPxuwH".into()),
        duration: (kind == MediaKind::Video).then_some(37.4),
        renditions: match kind {
            MediaKind::Video => vec![Rendition::Poster, Rendition::Video],
            MediaKind::Photo => vec![Rendition::Thumb, Rendition::Display],
            _ => vec![],
        },
    }
}

/// A backup with three albums, some of which a gallery shows.
fn backup() -> Index {
    let mut no_preview = item(
        "dd00000000000004",
        "originals/Holidays/Spain 2009/IMG_0051.jpg",
        MediaKind::Photo,
        None,
    );
    no_preview.renditions.clear();
    build_index(
        "../",
        1_794_749_400,
        &[
            AlbumInput {
                path: vec!["Holidays".into(), "Spain 2009".into()],
                items: vec![
                    "aa00000000000001".into(),
                    "aa00000000000002".into(),
                    "aa00000000000003".into(),
                    "dd00000000000004".into(),
                    "ee00000000000005".into(),
                ],
            },
            AlbumInput {
                path: vec!["Mum's card".into()],
                items: vec!["bb00000000000001".into(), "aa00000000000001".into()],
            },
            AlbumInput {
                path: vec!["Private".into()],
                items: vec!["cc00000000000001".into()],
            },
        ],
        vec![
            item(
                "aa00000000000001",
                "originals/Holidays/Spain 2009/IMG_0048.jpg",
                MediaKind::Photo,
                Some(("2009-07-12T21:03:11", DateSource::Exif)),
            ),
            item(
                "aa00000000000002",
                "originals/Holidays/Spain 2009/IMG_0049.jpg",
                MediaKind::Photo,
                Some(("2015-01-01T10:00:00", DateSource::Modified)),
            ),
            item(
                "aa00000000000003",
                "originals/Holidays/Spain 2009/MVI_0050.MOV",
                MediaKind::Video,
                Some(("2009-07-19T21:10:02", DateSource::Video)),
            ),
            no_preview,
            item(
                "ee00000000000005",
                "originals/Holidays/Spain 2009/notes.pdf",
                MediaKind::Other,
                None,
            ),
            item(
                "bb00000000000001",
                "originals/Mum's card/IMG_0052.jpg",
                MediaKind::Photo,
                None,
            ),
            item(
                "cc00000000000001",
                "originals/Private/secret-name.jpg",
                MediaKind::Photo,
                Some(("2010-01-01T00:00:00", DateSource::Exif)),
            ),
        ],
    )
}

fn input(download: bool) -> GalleryInput {
    GalleryInput {
        title: "Family photos".into(),
        settings: BTreeMap::from([
            ("accent".to_string(), SettingValue::Text("Blue".into())),
            ("names".to_string(), SettingValue::Switch(false)),
        ]),
        download_originals: download,
        paths: GalleryPaths::standard(true),
        published_unix: 1_794_749_400,
    }
}

fn all(album: &str) -> Chosen {
    Chosen {
        album: album.into(),
        items: None,
    }
}

#[test]
fn a_gallery_holds_only_what_was_chosen() {
    let index = backup();
    let chosen = [
        all("holidays-spain-2009"),
        Chosen {
            album: "mum-s-card".into(),
            items: Some(vec!["bb00000000000001".into(), "cc00000000000001".into()]),
        },
    ];
    let (gallery, parts) = build_gallery(&index, &chosen, input(false));
    assert_eq!(parts.len(), 1);
    assert_eq!(gallery.parts, 1);
    let ids: Vec<&str> = parts[0].items.iter().map(|i| i.id.as_str()).collect();
    // The document and the photo with no preview are left out; so is the
    // photo from an album that was not chosen, even when named.
    assert_eq!(
        ids,
        [
            "aa00000000000001",
            "aa00000000000002",
            "aa00000000000003",
            "bb00000000000001"
        ]
    );
    assert_eq!(gallery.items, 4);
    let collections = parts[0].collections.as_ref().unwrap();
    assert_eq!(collections.len(), 2);
    let spain = &collections[0];
    assert_eq!(spain.title, "Spain 2009");
    assert_eq!(spain.within, ["Holidays"]);
    assert_eq!((spain.photos, spain.videos), (2, 1));
    assert_eq!(
        (spain.from.as_deref(), spain.to.as_deref()),
        (Some("2009-07-12"), Some("2009-07-19"))
    );
    assert_eq!(spain.cover, "aa00000000000001");
    assert_eq!(collections[1].title, "Mum's card");
    assert_eq!((collections[1].photos, collections[1].videos), (1, 0));
    assert!(collections[1].from.is_none() && collections[1].within.is_empty());

    // Nothing anywhere names, counts or dates what was not chosen.
    let said = serde_json::to_string(&(&gallery, &parts)).unwrap();
    for left_out in [
        "cc00000000000001",
        "secret-name",
        "Private",
        "2010",
        "dd00000000000004",
        "IMG_0051",
        "notes.pdf",
    ] {
        assert!(!said.contains(left_out), "{left_out} is in {said}");
    }
    // Nor where the files sit on the owner's computer or in the backup.
    assert!(
        !said.contains("originals/Holidays") && !said.contains("baseUrl"),
        "{said}"
    );
}

#[test]
fn each_item_says_what_a_template_needs_and_no_more() {
    let (_, parts) = build_gallery(&backup(), &[all("holidays-spain-2009")], input(true));
    let items = serde_json::to_value(&parts[0].items).unwrap();
    assert_eq!(
        items[0],
        json!({
            "id": "aa00000000000001",
            "collection": "holidays-spain-2009",
            "kind": "photo",
            "name": "IMG_0048.jpg",
            "w": 4032,
            "h": 3024,
            "taken": "2009-07-12T21:03:11",
            "dateSource": "exif",
            "blurhash": "LKO2?U%2Tw=w]~RBVZRi};RPxuwH",
            "previews": ["thumb", "display"],
        })
    );
    // A modified time is not when a picture was taken, so it is not given.
    assert!(items[1].get("taken").is_none() && items[1].get("dateSource").is_none());
    assert_eq!(items[2]["kind"], "video");
    assert_eq!(items[2]["duration"], 37.4);
    assert_eq!(items[2]["previews"], json!(["poster", "video"]));
    // Never a position, a camera, or any field the index has for itself.
    for item in items.as_array().unwrap() {
        for key in item.as_object().unwrap().keys() {
            assert!(
                [
                    "id",
                    "collection",
                    "kind",
                    "name",
                    "w",
                    "h",
                    "taken",
                    "dateSource",
                    "duration",
                    "blurhash",
                    "previews"
                ]
                .contains(&key.as_str()),
                "{key}"
            );
        }
    }
}

#[test]
fn originals_are_offered_only_when_the_owner_allows_it() {
    let (off, _) = build_gallery(&backup(), &[all("holidays-spain-2009")], input(false));
    assert!(!off.download_originals);
    assert_eq!(off.paths.original, None);
    let v = serde_json::to_value(&off).unwrap();
    assert!(v["paths"].get("original").is_none(), "{v}");

    let (on, _) = build_gallery(&backup(), &[all("holidays-spain-2009")], input(true));
    assert!(on.download_originals);
    assert_eq!(on.paths.original.as_deref(), Some("originals/{id}/{name}"));

    // Allowed, but with nowhere to fetch them from, is not allowed.
    let mut nowhere = input(true);
    nowhere.paths.original = None;
    let (none, _) = build_gallery(&backup(), &[all("holidays-spain-2009")], nowhere);
    assert!(!none.download_originals);
}

#[test]
fn gallery_json_says_where_everything_is_relative_to_itself() {
    let (gallery, _) = build_gallery(&backup(), &[all("holidays-spain-2009")], input(true));
    let v = serde_json::to_value(&gallery).unwrap();
    assert_eq!(v["contract"], "template@1");
    assert_eq!(v["title"], "Family photos");
    assert_eq!(v["settings"], json!({ "accent": "Blue", "names": false }));
    assert_eq!(v["published"], "2026-11-15T13:30:00Z");
    for (_, path) in v["paths"].as_object().unwrap() {
        let path = path.as_str().unwrap();
        assert!(
            !path.contains("://") && !path.starts_with('/') && !path.contains(".."),
            "{path}"
        );
    }
}

#[test]
fn a_big_gallery_comes_in_parts_with_collections_in_the_first() {
    let many: Vec<ItemInput> = (0..1_234)
        .map(|n| {
            item(
                &format!("{n:016x}"),
                &format!("originals/Big/IMG_{n:04}.jpg"),
                MediaKind::Photo,
                None,
            )
        })
        .collect();
    let ids: Vec<String> = many.iter().map(|i| i.id.clone()).collect();
    let small = vec![item(
        "ff00000000000001",
        "originals/Small/IMG_0048.jpg",
        MediaKind::Photo,
        None,
    )];
    let index = build_index(
        "../",
        0,
        &[
            AlbumInput {
                path: vec!["Big".into()],
                items: ids,
            },
            AlbumInput {
                path: vec!["Small".into()],
                items: vec!["ff00000000000001".into()],
            },
        ],
        many.into_iter().chain(small).collect(),
    );
    let (gallery, parts) = build_gallery(&index, &[all("big"), all("small")], input(false));
    assert_eq!(gallery.items, 1_235);
    assert_eq!(gallery.parts, 3);
    let sizes: Vec<usize> = parts.iter().map(|p| p.items.len()).collect();
    assert_eq!(sizes, [ITEMS_PER_PART, ITEMS_PER_PART, 235]);
    assert_eq!(parts.iter().map(|p| p.part).collect::<Vec<_>>(), [0, 1, 2]);
    assert!(parts[1].collections.is_none() && parts[2].collections.is_none());
    let collections = parts[0].collections.as_ref().unwrap();
    assert_eq!((collections[0].part, collections[1].part), (0, 2));
    // The first part is small enough to be quick on a phone.
    assert!(serde_json::to_vec(&parts[0]).unwrap().len() < 200_000);
}

#[test]
fn nothing_chosen_is_one_empty_part() {
    let (gallery, parts) = build_gallery(&backup(), &[], input(false));
    assert_eq!((gallery.items, gallery.parts), (0, 1));
    assert_eq!(parts[0].collections.as_deref(), Some(&[][..]));
    assert!(parts[0].items.is_empty());
    // An album that does not exist, or is chosen twice, changes nothing.
    let (_, parts) = build_gallery(
        &backup(),
        &[all("nowhere"), all("mum-s-card"), all("mum-s-card")],
        input(false),
    );
    assert_eq!(parts[0].collections.as_ref().unwrap().len(), 1);
    assert_eq!(parts[0].items.len(), 2, "one album's two items, once");
}

// ---- The schemas, and what is checked against them ----

fn schema_file(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("schema").join(name)
}

/// The schema files in the repository are what template designers read and
/// validate against, so they must match the code. After a deliberate
/// change: `KEEVORO_UPDATE_SCHEMA=1 cargo test -p keevoro-index`.
#[test]
fn the_published_gallery_schemas_match_the_code() {
    for (name, current) in [
        ("keevoro.gallery.v1.schema.json", gallery_schema_json()),
        ("keevoro.gallery-list.v1.schema.json", gallery_list_schema_json()),
    ] {
        let file = schema_file(name);
        if std::env::var_os("KEEVORO_UPDATE_SCHEMA").is_some() {
            std::fs::write(&file, &current).unwrap();
        }
        let saved = std::fs::read_to_string(&file).unwrap_or_default().replace("\r\n", "\n");
        assert_eq!(saved, current, "{name} is out of date; see the comment on this test");
    }
}

fn schema(name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(schema_file(name)).unwrap()).unwrap()
}

#[test]
fn the_examples_for_designers_follow_the_schemas() {
    let example = |name: &str| -> Value {
        serde_json::from_str(&std::fs::read_to_string(schema_file(&format!("examples/{name}"))).unwrap()).unwrap()
    };
    let gallery = schema("keevoro.gallery.v1.schema.json");
    let list = schema("keevoro.gallery-list.v1.schema.json");
    assert_eq!(validate(&gallery, &example("gallery.json")), Vec::<String>::new());
    assert_eq!(validate(&list, &example("list-0.json")), Vec::<String>::new());
}

#[test]
fn what_the_publisher_writes_follows_the_schemas() {
    let gallery = schema("keevoro.gallery.v1.schema.json");
    let list = schema("keevoro.gallery-list.v1.schema.json");
    for download in [false, true] {
        let (g, parts) = build_gallery(
            &backup(),
            &[all("holidays-spain-2009"), all("mum-s-card")],
            input(download),
        );
        assert_eq!(
            validate(&gallery, &serde_json::to_value(&g).unwrap()),
            Vec::<String>::new()
        );
        for p in parts {
            assert_eq!(
                validate(&list, &serde_json::to_value(&p).unwrap()),
                Vec::<String>::new()
            );
        }
    }
}

#[test]
fn the_schemas_catch_mistakes() {
    let gallery = schema("keevoro.gallery.v1.schema.json");
    let list = schema("keevoro.gallery-list.v1.schema.json");
    let good: Value =
        serde_json::from_str(&std::fs::read_to_string(schema_file("examples/list-0.json")).unwrap()).unwrap();
    for (change, at) in [
        (json!({ "items": [{ "id": "a" }] }), "/items/0"),
        (json!({ "part": -1 }), "/part"),
        (
            json!({ "items": [{ "id": "a", "collection": "c", "kind": "song", "name": "x", "previews": [] }] }),
            "/items/0/kind",
        ),
        (
            json!({ "items": [{ "id": "a", "collection": "c", "kind": "photo", "name": "x", "previews": [], "gps": [51.5, -0.1] }] }),
            "/items/0",
        ),
        (
            json!({ "items": [{ "id": "a", "collection": "c", "kind": "photo", "name": "x", "previews": [], "dateSource": "mtime" }] }),
            "/items/0/dateSource",
        ),
        (json!({ "extra": true }), ""),
    ] {
        let mut bad = good.clone();
        for (k, v) in change.as_object().unwrap() {
            bad[k] = v.clone();
        }
        let said = validate(&list, &bad);
        assert!(
            said.iter().any(|s| s.starts_with(&format!("{at}:"))),
            "{change}: {said:?}"
        );
    }
    let said = validate(&gallery, &json!({ "contract": "template@1" }));
    assert!(said.iter().any(|s| s.contains("title")), "{said:?}");
    let said = validate(
        &gallery,
        &json!({ "contract": "template@1", "title": "a", "settings": { "accent": 3 }, "downloadOriginals": false,
                 "paths": { "list": "", "thumb": "", "display": "", "poster": "", "video": "" }, "parts": 1, "items": 0, "published": "" }),
    );
    assert!(said.iter().any(|s| s.starts_with("/settings/accent:")), "{said:?}");
}

/// A small validator for the part of JSON Schema (2020-12) that these
/// schemas use. It refuses a keyword it does not know rather than pass
/// over it, so a schema can never be checked less than it says. Each
/// problem is `pointer: what`.
fn validate(schema: &Value, value: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    check(schema, schema, value, "", &mut problems);
    problems
}

fn check(root: &Value, schema: &Value, value: &Value, at: &str, problems: &mut Vec<String>) {
    let Some(rules) = schema.as_object() else {
        if schema == &Value::Bool(false) {
            problems.push(format!("{at}: is not allowed"));
        }
        return;
    };
    let say = |problems: &mut Vec<String>, what: String| problems.push(format!("{at}: {what}"));
    for (keyword, rule) in rules {
        match keyword.as_str() {
            "$schema" | "title" | "description" | "format" | "$defs" | "default" | "examples" => {}
            "properties" | "additionalProperties" => {
                // Both are read together, by check_properties.
            }
            "$ref" => {
                let name = rule.as_str().and_then(|r| r.strip_prefix("#/$defs/")).unwrap();
                let target = &root["$defs"][name];
                assert!(!target.is_null(), "no definition {name}");
                check(root, target, value, at, problems);
            }
            "type" => {
                let types: Vec<&str> = match rule {
                    Value::String(t) => vec![t.as_str()],
                    Value::Array(ts) => ts.iter().filter_map(Value::as_str).collect(),
                    _ => panic!("odd type {rule}"),
                };
                let fits = types.iter().any(|t| match *t {
                    "object" => value.is_object(),
                    "array" => value.is_array(),
                    "string" => value.is_string(),
                    "boolean" => value.is_boolean(),
                    "null" => value.is_null(),
                    "number" => value.is_number(),
                    "integer" => value.is_i64() || value.is_u64(),
                    other => panic!("unknown type {other}"),
                });
                if !fits {
                    say(problems, format!("should be {}", types.join(" or ")));
                }
            }
            "enum" => {
                if !rule.as_array().unwrap().contains(value) {
                    say(problems, format!("{value} isn't one of {rule}"));
                }
            }
            "const" => {
                if rule != value {
                    say(problems, format!("should be {rule}"));
                }
            }
            "minimum" => {
                if value.as_f64().is_some_and(|n| n < rule.as_f64().unwrap()) {
                    say(problems, format!("should be at least {rule}"));
                }
            }
            "maximum" => {
                if value.as_f64().is_some_and(|n| n > rule.as_f64().unwrap()) {
                    say(problems, format!("should be at most {rule}"));
                }
            }
            "required" => {
                if let Some(object) = value.as_object() {
                    for name in rule.as_array().unwrap() {
                        if !object.contains_key(name.as_str().unwrap()) {
                            say(problems, format!("{name} is missing"));
                        }
                    }
                }
            }
            "items" => {
                if let Some(list) = value.as_array() {
                    for (n, v) in list.iter().enumerate() {
                        check(root, rule, v, &format!("{at}/{n}"), problems);
                    }
                }
            }
            "anyOf" | "oneOf" => {
                let passing = rule
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|option| {
                        let mut inner = Vec::new();
                        check(root, option, value, at, &mut inner);
                        inner.is_empty()
                    })
                    .count();
                let fine = if keyword == "oneOf" { passing == 1 } else { passing >= 1 };
                if !fine {
                    say(problems, format!("doesn't fit {keyword}"));
                }
            }
            other => panic!("the test validator doesn't know {other:?}; teach it before using it"),
        }
    }
    check_properties(root, rules, value, at, problems);
}

/// `properties` and `additionalProperties`, which go together.
fn check_properties(
    root: &Value,
    rules: &serde_json::Map<String, Value>,
    value: &Value,
    at: &str,
    problems: &mut Vec<String>,
) {
    let Some(object) = value.as_object() else {
        return;
    };
    let properties = rules.get("properties").and_then(Value::as_object);
    if properties.is_none() && !rules.contains_key("additionalProperties") {
        return;
    }
    for (name, v) in object {
        let here = format!("{at}/{name}");
        match properties.and_then(|p| p.get(name)) {
            Some(rule) => check(root, rule, v, &here, problems),
            None => match rules.get("additionalProperties") {
                Some(Value::Bool(false)) => problems.push(format!("{at}: {name:?} isn't a field it may have")),
                Some(rule) => check(root, rule, v, &here, problems),
                None => {}
            },
        }
    }
}

#[test]
fn only_photos_and_videos_with_their_small_picture_can_be_shown() {
    let mut photo = item("9f2c4be1a07d3300", "originals/IMG_0048.jpg", MediaKind::Photo, None);
    let mut video = item("9f2c4be1a07d3301", "originals/MVI_0050.MOV", MediaKind::Video, None);
    let other = item("9f2c4be1a07d3302", "originals/notes.txt", MediaKind::Other, None);
    let index = build_index("../", 0, &[], vec![photo.clone(), video.clone(), other]);
    assert!(shows_in_a_gallery(&index.items["9f2c4be1a07d3300"]));
    assert!(shows_in_a_gallery(&index.items["9f2c4be1a07d3301"]));
    assert!(!shows_in_a_gallery(&index.items["9f2c4be1a07d3302"]), "not a picture");
    // A screen-sized picture alone, or a playable video without its still,
    // is not enough: the grid shows the small one.
    photo.renditions = vec![Rendition::Display];
    video.renditions = vec![Rendition::Video];
    let index = build_index("../", 0, &[], vec![photo, video]);
    assert!(!shows_in_a_gallery(&index.items["9f2c4be1a07d3300"]));
    assert!(!shows_in_a_gallery(&index.items["9f2c4be1a07d3301"]));
}
