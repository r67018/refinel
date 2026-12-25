//! Structured semantic document model used by AI editing tools.
//!
//! The AI never authors `.rfl` source text directly. It reads a JSON document
//! representation of the app and edits it with structured operations which are
//! rendered to canonical S-expressions by the printer module.

use crate::ast::{
    ActionDecl, App, AssetDecl, ComponentDecl, ComponentParamKind, DerivedDecl, EnumDecl, Expr,
    FnDecl, Pattern, PayloadPattern, PropValue, RecordDecl, Screen, ScreenChangeHookDecl,
    ScreenHookDecl, StateDecl, Stmt, StyleDef, TickDecl, Tokens, ValueType, ViewNode,
    ViewStateOverride,
};
use crate::sexpr::format_number;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

macro_rules! impl_value_serde {
    ($ty:ty) => {
        impl Serialize for $ty {
            fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
            where
                S: Serializer,
            {
                self.to_json_value().serialize(serializer)
            }
        }

        impl<'de> Deserialize<'de> for $ty {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: Deserializer<'de>,
            {
                let value = Value::deserialize(deserializer)?;
                Self::from_json_value(&value).map_err(serde::de::Error::custom)
            }
        }
    };
}

fn expect_string<'a>(value: &'a Value, field: &str) -> Result<&'a str, String> {
    value
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("'{field}' must be a string"))
}

fn expect_array<'a>(value: &'a Value, field: &str) -> Result<&'a Vec<Value>, String> {
    value
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("'{field}' must be an array"))
}

fn number_value(value: f64) -> Value {
    serde_json::Number::from_f64(value)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeSpec {
    Int,
    Float,
    Bool,
    String,
    Unit,
    Named(String),
    List(Box<TypeSpec>),
    Option(Box<TypeSpec>),
    Result {
        ok: Box<TypeSpec>,
        err: Box<TypeSpec>,
    },
}

impl TypeSpec {
    pub fn from_ast(ty: &ValueType) -> Self {
        match ty {
            ValueType::Int => TypeSpec::Int,
            ValueType::Float => TypeSpec::Float,
            ValueType::Bool => TypeSpec::Bool,
            ValueType::String => TypeSpec::String,
            ValueType::Unit => TypeSpec::Unit,
            ValueType::Named(name) => TypeSpec::Named(name.clone()),
            ValueType::List(inner) => TypeSpec::List(Box::new(TypeSpec::from_ast(inner))),
            ValueType::Option(inner) => TypeSpec::Option(Box::new(TypeSpec::from_ast(inner))),
            ValueType::Result { ok, err } => TypeSpec::Result {
                ok: Box::new(TypeSpec::from_ast(ok)),
                err: Box::new(TypeSpec::from_ast(err)),
            },
        }
    }

    pub fn to_json_value(&self) -> Value {
        match self {
            TypeSpec::Int => Value::String("int".to_string()),
            TypeSpec::Float => Value::String("float".to_string()),
            TypeSpec::Bool => Value::String("bool".to_string()),
            TypeSpec::String => Value::String("string".to_string()),
            TypeSpec::Unit => Value::String("unit".to_string()),
            TypeSpec::Named(name) => Value::String(name.clone()),
            TypeSpec::List(inner) => {
                let mut map = Map::new();
                map.insert("list".to_string(), inner.to_json_value());
                Value::Object(map)
            }
            TypeSpec::Option(inner) => {
                let mut map = Map::new();
                map.insert("option".to_string(), inner.to_json_value());
                Value::Object(map)
            }
            TypeSpec::Result { ok, err } => {
                let mut inner = Map::new();
                inner.insert("ok".to_string(), ok.to_json_value());
                inner.insert("err".to_string(), err.to_json_value());
                let mut map = Map::new();
                map.insert("result".to_string(), Value::Object(inner));
                Value::Object(map)
            }
        }
    }

    pub fn from_json_value(value: &Value) -> Result<Self, String> {
        match value {
            Value::String(raw) => match raw.as_str() {
                "int" => Ok(TypeSpec::Int),
                "float" => Ok(TypeSpec::Float),
                "bool" => Ok(TypeSpec::Bool),
                "string" => Ok(TypeSpec::String),
                "unit" => Ok(TypeSpec::Unit),
                "list" | "option" | "result" => Err(format!(
                    "compound type '{raw}' must be written as {{\"{raw}\": ...}}"
                )),
                other => Ok(TypeSpec::Named(other.to_string())),
            },
            Value::Object(map) => {
                if let Some(inner) = map.get("list") {
                    return Ok(TypeSpec::List(Box::new(TypeSpec::from_json_value(inner)?)));
                }
                if let Some(inner) = map.get("option") {
                    return Ok(TypeSpec::Option(Box::new(TypeSpec::from_json_value(
                        inner,
                    )?)));
                }
                if let Some(inner) = map.get("result") {
                    let ok = inner
                        .get("ok")
                        .ok_or_else(|| "result type requires 'ok'".to_string())?;
                    let err = inner
                        .get("err")
                        .ok_or_else(|| "result type requires 'err'".to_string())?;
                    return Ok(TypeSpec::Result {
                        ok: Box::new(TypeSpec::from_json_value(ok)?),
                        err: Box::new(TypeSpec::from_json_value(err)?),
                    });
                }
                if let Some(name) = map.get("name").and_then(Value::as_str) {
                    return Ok(TypeSpec::Named(name.to_string()));
                }
                Err("type object must use 'list', 'option', 'result', or 'name'".to_string())
            }
            _ => Err("type must be a string or an object".to_string()),
        }
    }
}

impl_value_serde!(TypeSpec);

// ---------------------------------------------------------------------------
// Expressions
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamSpec {
    pub name: String,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub ty: Option<TypeSpec>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BindingSpec {
    pub name: String,
    pub value: ExprSpec,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExprMatchArmSpec {
    pub pattern: PatternSpec,
    pub body: ExprSpec,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprSpec {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Var(String),
    List {
        items: Vec<ExprSpec>,
        elem_type: Option<TypeSpec>,
    },
    Record {
        type_name: String,
        fields: BTreeMap<String, ExprSpec>,
    },
    Field {
        target: Box<ExprSpec>,
        field: String,
    },
    RecordUpdate {
        base: Box<ExprSpec>,
        updates: BTreeMap<String, ExprSpec>,
    },
    EnumVariant {
        enum_name: String,
        variant: String,
        payload: Option<Box<ExprSpec>>,
    },
    Some(Box<ExprSpec>),
    None {
        ty: Option<TypeSpec>,
    },
    Ok(Box<ExprSpec>),
    Err(Box<ExprSpec>),
    Let {
        bindings: Vec<BindingSpec>,
        body: Box<ExprSpec>,
    },
    Match {
        scrutinee: Box<ExprSpec>,
        arms: Vec<ExprMatchArmSpec>,
    },
    Lambda {
        params: Vec<ParamSpec>,
        body: Box<ExprSpec>,
    },
    Binary {
        op: String,
        left: Box<ExprSpec>,
        right: Box<ExprSpec>,
    },
    Unary {
        op: String,
        expr: Box<ExprSpec>,
    },
    StrConcat {
        args: Vec<ExprSpec>,
    },
    CallCapability {
        name: String,
        args: Vec<ExprSpec>,
    },
    Call {
        name: String,
        args: Vec<ExprSpec>,
    },
    InteractionQuery {
        kind: crate::ast::InteractionQueryKind,
        target: Option<String>,
    },
    If {
        cond: Box<ExprSpec>,
        then_expr: Box<ExprSpec>,
        else_expr: Box<ExprSpec>,
    },
}

fn parse_bindings(value: &Value, field: &str) -> Result<Vec<BindingSpec>, String> {
    let items = value
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("'{field}' must be an array of {{name, value}} bindings"))?;
    if items.is_empty() {
        return Err(format!("'{field}' must contain at least one binding"));
    }
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let name = expect_string(item, "name")?.to_string();
        let val = item
            .get("value")
            .ok_or_else(|| format!("binding '{name}' requires 'value'"))?;
        out.push(BindingSpec {
            name,
            value: ExprSpec::from_json_value(val)?,
        });
    }
    Ok(out)
}

fn parse_expr_args(value: &Value, field: &str) -> Result<Vec<ExprSpec>, String> {
    let items = value
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("'{field}' must be an array of expressions"))?;
    items.iter().map(ExprSpec::from_json_value).collect()
}

fn parse_fields(value: &Value, field: &str) -> Result<BTreeMap<String, ExprSpec>, String> {
    let obj = value
        .get(field)
        .and_then(Value::as_object)
        .ok_or_else(|| format!("'{field}' must be an object mapping field names to expressions"))?;
    let mut out = BTreeMap::new();
    for (name, val) in obj {
        out.insert(name.clone(), ExprSpec::from_json_value(val)?);
    }
    Ok(out)
}

impl ExprSpec {
    pub fn from_ast(expr: &Expr) -> Self {
        match expr {
            Expr::Int(v, _) => ExprSpec::Int(*v),
            Expr::Float(v, _) => ExprSpec::Float(*v),
            Expr::Bool(v, _) => ExprSpec::Bool(*v),
            Expr::Str(v, _) => ExprSpec::Str(v.clone()),
            Expr::Var(name, _) => ExprSpec::Var(name.clone()),
            Expr::ListLiteral { items, elem_ty, .. } => ExprSpec::List {
                items: items.iter().map(ExprSpec::from_ast).collect(),
                elem_type: elem_ty.as_ref().map(TypeSpec::from_ast),
            },
            Expr::RecordConstruct {
                type_name, fields, ..
            } => ExprSpec::Record {
                type_name: type_name.clone(),
                fields: fields
                    .iter()
                    .map(|f| (f.name.clone(), ExprSpec::from_ast(&f.value)))
                    .collect(),
            },
            Expr::FieldAccess { target, field, .. } => ExprSpec::Field {
                target: Box::new(ExprSpec::from_ast(target)),
                field: field.clone(),
            },
            Expr::RecordUpdate { base, updates, .. } => ExprSpec::RecordUpdate {
                base: Box::new(ExprSpec::from_ast(base)),
                updates: updates
                    .iter()
                    .map(|f| (f.name.clone(), ExprSpec::from_ast(&f.value)))
                    .collect(),
            },
            Expr::EnumConstruct {
                enum_name,
                variant,
                payload,
                ..
            } => ExprSpec::EnumVariant {
                enum_name: enum_name.clone(),
                variant: variant.clone(),
                payload: payload.as_ref().map(|e| Box::new(ExprSpec::from_ast(e))),
            },
            Expr::Some(inner, _) => ExprSpec::Some(Box::new(ExprSpec::from_ast(inner))),
            Expr::None { ty, .. } => ExprSpec::None {
                ty: ty.as_ref().map(TypeSpec::from_ast),
            },
            Expr::Ok(inner, _) => ExprSpec::Ok(Box::new(ExprSpec::from_ast(inner))),
            Expr::Err(inner, _) => ExprSpec::Err(Box::new(ExprSpec::from_ast(inner))),
            Expr::Let { bindings, body, .. } => ExprSpec::Let {
                bindings: bindings
                    .iter()
                    .map(|b| BindingSpec {
                        name: b.name.clone(),
                        value: ExprSpec::from_ast(&b.value),
                    })
                    .collect(),
                body: Box::new(ExprSpec::from_ast(body)),
            },
            Expr::Match {
                scrutinee, arms, ..
            } => ExprSpec::Match {
                scrutinee: Box::new(ExprSpec::from_ast(scrutinee)),
                arms: arms
                    .iter()
                    .map(|arm| ExprMatchArmSpec {
                        pattern: PatternSpec::from_ast(&arm.pattern),
                        body: ExprSpec::from_ast(&arm.body),
                    })
                    .collect(),
            },
            Expr::Lambda { params, body, .. } => ExprSpec::Lambda {
                params: params
                    .iter()
                    .map(|p| ParamSpec {
                        name: p.name.clone(),
                        ty: p.ty.as_ref().map(TypeSpec::from_ast),
                    })
                    .collect(),
                body: Box::new(ExprSpec::from_ast(body)),
            },
            Expr::Binary {
                op, left, right, ..
            } => ExprSpec::Binary {
                op: binary_op_name(*op).to_string(),
                left: Box::new(ExprSpec::from_ast(left)),
                right: Box::new(ExprSpec::from_ast(right)),
            },
            Expr::Unary { op, expr, .. } => ExprSpec::Unary {
                op: unary_op_name(*op).to_string(),
                expr: Box::new(ExprSpec::from_ast(expr)),
            },
            Expr::StrConcat { args, .. } => ExprSpec::StrConcat {
                args: args.iter().map(ExprSpec::from_ast).collect(),
            },
            Expr::CallCapability {
                capability, args, ..
            } => ExprSpec::CallCapability {
                name: capability.clone(),
                args: args.iter().map(ExprSpec::from_ast).collect(),
            },
            Expr::Call { name, args, .. } => ExprSpec::Call {
                name: name.clone(),
                args: args.iter().map(ExprSpec::from_ast).collect(),
            },
            Expr::InteractionQuery {
                kind, target_id, ..
            } => ExprSpec::InteractionQuery {
                kind: *kind,
                target: target_id.clone(),
            },
            Expr::If {
                cond,
                then_expr,
                else_expr,
                ..
            } => ExprSpec::If {
                cond: Box::new(ExprSpec::from_ast(cond)),
                then_expr: Box::new(ExprSpec::from_ast(then_expr)),
                else_expr: Box::new(ExprSpec::from_ast(else_expr)),
            },
        }
    }

    pub fn to_json_value(&self) -> Value {
        match self {
            ExprSpec::Int(v) => Value::Number((*v).into()),
            ExprSpec::Float(v) => number_value(*v),
            ExprSpec::Bool(v) => Value::Bool(*v),
            ExprSpec::Str(v) => Value::String(v.clone()),
            ExprSpec::Var(name) => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("var".to_string()));
                map.insert("name".to_string(), Value::String(name.clone()));
                Value::Object(map)
            }
            ExprSpec::List { items, elem_type } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("list".to_string()));
                map.insert(
                    "items".to_string(),
                    Value::Array(items.iter().map(ExprSpec::to_json_value).collect()),
                );
                if let Some(elem_type) = elem_type {
                    map.insert("elem_type".to_string(), elem_type.to_json_value());
                }
                Value::Object(map)
            }
            ExprSpec::Record { type_name, fields } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("record".to_string()));
                map.insert("type".to_string(), Value::String(type_name.clone()));
                let mut field_map = Map::new();
                for (name, val) in fields {
                    field_map.insert(name.clone(), val.to_json_value());
                }
                map.insert("fields".to_string(), Value::Object(field_map));
                Value::Object(map)
            }
            ExprSpec::Field { target, field } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("field".to_string()));
                map.insert("target".to_string(), target.to_json_value());
                map.insert("field".to_string(), Value::String(field.clone()));
                Value::Object(map)
            }
            ExprSpec::RecordUpdate { base, updates } => {
                let mut map = Map::new();
                map.insert(
                    "kind".to_string(),
                    Value::String("record_update".to_string()),
                );
                map.insert("base".to_string(), base.to_json_value());
                let mut update_map = Map::new();
                for (name, val) in updates {
                    update_map.insert(name.clone(), val.to_json_value());
                }
                map.insert("updates".to_string(), Value::Object(update_map));
                Value::Object(map)
            }
            ExprSpec::EnumVariant {
                enum_name,
                variant,
                payload,
            } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("enum".to_string()));
                map.insert("enum".to_string(), Value::String(enum_name.clone()));
                map.insert("variant".to_string(), Value::String(variant.clone()));
                if let Some(payload) = payload {
                    map.insert("payload".to_string(), payload.to_json_value());
                }
                Value::Object(map)
            }
            ExprSpec::Some(inner) => unary_expr_json("some", inner),
            ExprSpec::Ok(inner) => unary_expr_json("ok", inner),
            ExprSpec::Err(inner) => unary_expr_json("err", inner),
            ExprSpec::None { ty } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("none".to_string()));
                if let Some(ty) = ty {
                    map.insert("type".to_string(), ty.to_json_value());
                }
                Value::Object(map)
            }
            ExprSpec::Let { bindings, body } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("let".to_string()));
                map.insert(
                    "bindings".to_string(),
                    Value::Array(
                        bindings
                            .iter()
                            .map(|b| {
                                let mut item = Map::new();
                                item.insert("name".to_string(), Value::String(b.name.clone()));
                                item.insert("value".to_string(), b.value.to_json_value());
                                Value::Object(item)
                            })
                            .collect(),
                    ),
                );
                map.insert("body".to_string(), body.to_json_value());
                Value::Object(map)
            }
            ExprSpec::Match { scrutinee, arms } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("match".to_string()));
                map.insert("scrutinee".to_string(), scrutinee.to_json_value());
                map.insert(
                    "arms".to_string(),
                    Value::Array(
                        arms.iter()
                            .map(|arm| {
                                let mut item = Map::new();
                                item.insert("pattern".to_string(), arm.pattern.to_json_value());
                                item.insert("body".to_string(), arm.body.to_json_value());
                                Value::Object(item)
                            })
                            .collect(),
                    ),
                );
                Value::Object(map)
            }
            ExprSpec::Lambda { params, body } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("lambda".to_string()));
                map.insert("params".to_string(), params_to_json(params));
                map.insert("body".to_string(), body.to_json_value());
                Value::Object(map)
            }
            ExprSpec::Binary { op, left, right } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("binary".to_string()));
                map.insert("op".to_string(), Value::String(op.clone()));
                map.insert("left".to_string(), left.to_json_value());
                map.insert("right".to_string(), right.to_json_value());
                Value::Object(map)
            }
            ExprSpec::Unary { op, expr } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("unary".to_string()));
                map.insert("op".to_string(), Value::String(op.clone()));
                map.insert("expr".to_string(), expr.to_json_value());
                Value::Object(map)
            }
            ExprSpec::StrConcat { args } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("str".to_string()));
                map.insert(
                    "args".to_string(),
                    Value::Array(args.iter().map(ExprSpec::to_json_value).collect()),
                );
                Value::Object(map)
            }
            ExprSpec::CallCapability { name, args } => {
                let mut map = Map::new();
                map.insert(
                    "kind".to_string(),
                    Value::String("capability_call".to_string()),
                );
                map.insert("name".to_string(), Value::String(name.clone()));
                map.insert(
                    "args".to_string(),
                    Value::Array(args.iter().map(ExprSpec::to_json_value).collect()),
                );
                Value::Object(map)
            }
            ExprSpec::Call { name, args } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("call".to_string()));
                map.insert("name".to_string(), Value::String(name.clone()));
                map.insert(
                    "args".to_string(),
                    Value::Array(args.iter().map(ExprSpec::to_json_value).collect()),
                );
                Value::Object(map)
            }
            ExprSpec::InteractionQuery { kind, target } => {
                let mut map = Map::new();
                map.insert(
                    "kind".to_string(),
                    Value::String("interaction_query".to_string()),
                );
                let q = match kind {
                    crate::ast::InteractionQueryKind::Hovered => "hovered",
                    crate::ast::InteractionQueryKind::Pressed => "pressed",
                    crate::ast::InteractionQueryKind::Focused => "focused",
                };
                map.insert("query".to_string(), Value::String(q.to_string()));
                if let Some(target) = target {
                    map.insert("target".to_string(), Value::String(target.clone()));
                }
                Value::Object(map)
            }
            ExprSpec::If {
                cond,
                then_expr,
                else_expr,
            } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("if".to_string()));
                map.insert("cond".to_string(), cond.to_json_value());
                map.insert("then".to_string(), then_expr.to_json_value());
                map.insert("else".to_string(), else_expr.to_json_value());
                Value::Object(map)
            }
        }
    }

    pub fn from_json_value(value: &Value) -> Result<Self, String> {
        match value {
            Value::Number(number) => {
                if let Some(int) = number.as_i64() {
                    Ok(ExprSpec::Int(int))
                } else if let Some(float) = number.as_f64() {
                    Ok(ExprSpec::Float(float))
                } else {
                    Err(format!("unsupported number '{number}'"))
                }
            }
            Value::Bool(value) => Ok(ExprSpec::Bool(*value)),
            Value::String(value) => Ok(ExprSpec::Str(value.clone())),
            Value::Array(_) => {
                Err("use {\"kind\":\"list\",\"items\":[...]} for list expressions".to_string())
            }
            Value::Object(map) => {
                let kind = map
                    .get("kind")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "expression object requires a string 'kind'".to_string())?;
                match kind {
                    "var" => Ok(ExprSpec::Var(expect_string(value, "name")?.to_string())),
                    "list" => {
                        let items =
                            map.get("items").and_then(Value::as_array).ok_or_else(|| {
                                "'list' expression requires 'items' array".to_string()
                            })?;
                        let items = items
                            .iter()
                            .map(ExprSpec::from_json_value)
                            .collect::<Result<Vec<_>, _>>()?;
                        let elem_type = match map.get("elem_type").or_else(|| map.get("elem_ty")) {
                            Some(t) if !t.is_null() => Some(TypeSpec::from_json_value(t)?),
                            _ => None,
                        };
                        Ok(ExprSpec::List { items, elem_type })
                    }
                    "record" => Ok(ExprSpec::Record {
                        type_name: expect_string(value, "type")?.to_string(),
                        fields: parse_fields(value, "fields")?,
                    }),
                    "field" => Ok(ExprSpec::Field {
                        target: Box::new(ExprSpec::from_json_value(
                            map.get("target").ok_or_else(|| {
                                "'field' expression requires 'target'".to_string()
                            })?,
                        )?),
                        field: expect_string(value, "field")?.to_string(),
                    }),
                    "record_update" => Ok(ExprSpec::RecordUpdate {
                        base: Box::new(ExprSpec::from_json_value(
                            map.get("base")
                                .ok_or_else(|| "'record_update' requires 'base'".to_string())?,
                        )?),
                        updates: parse_fields(value, "updates")?,
                    }),
                    "enum" => {
                        let payload = match map.get("payload") {
                            Some(v) if !v.is_null() => {
                                Some(Box::new(ExprSpec::from_json_value(v)?))
                            }
                            _ => None,
                        };
                        Ok(ExprSpec::EnumVariant {
                            enum_name: expect_string(value, "enum")?.to_string(),
                            variant: expect_string(value, "variant")?.to_string(),
                            payload,
                        })
                    }
                    "some" => Ok(ExprSpec::Some(Box::new(ExprSpec::from_json_value(
                        map.get("value")
                            .ok_or_else(|| "'some' requires 'value'".to_string())?,
                    )?))),
                    "ok" => Ok(ExprSpec::Ok(Box::new(ExprSpec::from_json_value(
                        map.get("value")
                            .ok_or_else(|| "'ok' requires 'value'".to_string())?,
                    )?))),
                    "err" => Ok(ExprSpec::Err(Box::new(ExprSpec::from_json_value(
                        map.get("value")
                            .ok_or_else(|| "'err' requires 'value'".to_string())?,
                    )?))),
                    "none" => {
                        let ty = match map.get("type") {
                            Some(v) if !v.is_null() => Some(TypeSpec::from_json_value(v)?),
                            _ => None,
                        };
                        Ok(ExprSpec::None { ty })
                    }
                    "let" => Ok(ExprSpec::Let {
                        bindings: parse_bindings(value, "bindings")?,
                        body: Box::new(ExprSpec::from_json_value(
                            map.get("body")
                                .ok_or_else(|| "'let' requires 'body'".to_string())?,
                        )?),
                    }),
                    "match" => {
                        let scrutinee = Box::new(ExprSpec::from_json_value(
                            map.get("scrutinee")
                                .ok_or_else(|| "'match' requires 'scrutinee'".to_string())?,
                        )?);
                        let arms = expect_array(value, "arms")?
                            .iter()
                            .map(|arm| {
                                let pattern = arm
                                    .get("pattern")
                                    .ok_or_else(|| "match arm requires 'pattern'".to_string())?;
                                let body = arm
                                    .get("body")
                                    .ok_or_else(|| "match arm requires 'body'".to_string())?;
                                Ok(ExprMatchArmSpec {
                                    pattern: PatternSpec::from_json_value(pattern)?,
                                    body: ExprSpec::from_json_value(body)?,
                                })
                            })
                            .collect::<Result<Vec<_>, String>>()?;
                        if arms.is_empty() {
                            return Err("'match' requires at least one arm".to_string());
                        }
                        Ok(ExprSpec::Match { scrutinee, arms })
                    }
                    "lambda" => Ok(ExprSpec::Lambda {
                        params: params_from_json(value, "params")?,
                        body: Box::new(ExprSpec::from_json_value(
                            map.get("body")
                                .ok_or_else(|| "'lambda' requires 'body'".to_string())?,
                        )?),
                    }),
                    "binary" => Ok(ExprSpec::Binary {
                        op: expect_string(value, "op")?.to_string(),
                        left: Box::new(ExprSpec::from_json_value(
                            map.get("left")
                                .ok_or_else(|| "'binary' requires 'left'".to_string())?,
                        )?),
                        right: Box::new(ExprSpec::from_json_value(
                            map.get("right")
                                .ok_or_else(|| "'binary' requires 'right'".to_string())?,
                        )?),
                    }),
                    "unary" => Ok(ExprSpec::Unary {
                        op: expect_string(value, "op")?.to_string(),
                        expr: Box::new(ExprSpec::from_json_value(
                            map.get("expr")
                                .ok_or_else(|| "'unary' requires 'expr'".to_string())?,
                        )?),
                    }),
                    "str" => Ok(ExprSpec::StrConcat {
                        args: parse_expr_args(value, "args")?,
                    }),
                    "capability_call" => Ok(ExprSpec::CallCapability {
                        name: expect_string(value, "name")?.to_string(),
                        args: match map.get("args") {
                            Some(v) if !v.is_null() => parse_expr_args(value, "args")?,
                            _ => Vec::new(),
                        },
                    }),
                    "call" => Ok(ExprSpec::Call {
                        name: expect_string(value, "name")?.to_string(),
                        args: match map.get("args") {
                            Some(v) if !v.is_null() => parse_expr_args(value, "args")?,
                            _ => Vec::new(),
                        },
                    }),
                    "interaction_query" => {
                        let query = expect_string(value, "query")?;
                        let kind = match query {
                            "hovered" | "hovered?" => crate::ast::InteractionQueryKind::Hovered,
                            "pressed" | "pressed?" => crate::ast::InteractionQueryKind::Pressed,
                            "focused" | "focused?" => crate::ast::InteractionQueryKind::Focused,
                            other => {
                                return Err(format!(
                                    "unknown interaction query '{other}' (expected 'hovered', 'pressed', or 'focused')"
                                ));
                            }
                        };
                        let target = match map.get("target") {
                            Some(Value::String(s)) => Some(s.clone()),
                            Some(Value::Null) | None => None,
                            Some(_) => {
                                return Err("'target' must be a node id string".to_string());
                            }
                        };
                        Ok(ExprSpec::InteractionQuery { kind, target })
                    }
                    "if" => Ok(ExprSpec::If {
                        cond: Box::new(ExprSpec::from_json_value(
                            map.get("cond")
                                .ok_or_else(|| "'if' requires 'cond'".to_string())?,
                        )?),
                        then_expr: Box::new(ExprSpec::from_json_value(
                            map.get("then")
                                .ok_or_else(|| "'if' requires 'then'".to_string())?,
                        )?),
                        else_expr: Box::new(ExprSpec::from_json_value(
                            map.get("else")
                                .ok_or_else(|| "'if' requires 'else'".to_string())?,
                        )?),
                    }),
                    other => Err(format!("unknown expression kind '{other}'")),
                }
            }
            Value::Null => Err("expression cannot be null".to_string()),
        }
    }
}

fn unary_expr_json(kind: &str, inner: &ExprSpec) -> Value {
    let mut map = Map::new();
    map.insert("kind".to_string(), Value::String(kind.to_string()));
    map.insert("value".to_string(), inner.to_json_value());
    Value::Object(map)
}

fn params_to_json(params: &[ParamSpec]) -> Value {
    Value::Array(
        params
            .iter()
            .map(|p| {
                let mut item = Map::new();
                item.insert("name".to_string(), Value::String(p.name.clone()));
                if let Some(ty) = &p.ty {
                    item.insert("type".to_string(), ty.to_json_value());
                }
                Value::Object(item)
            })
            .collect(),
    )
}

fn params_from_json(value: &Value, field: &str) -> Result<Vec<ParamSpec>, String> {
    let items = value
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("'{field}' must be an array of {{name, type?}} parameters"))?;
    items
        .iter()
        .map(|item| {
            let name = expect_string(item, "name")?.to_string();
            let ty = match item.get("type") {
                Some(v) if !v.is_null() => Some(TypeSpec::from_json_value(v)?),
                _ => None,
            };
            Ok(ParamSpec { name, ty })
        })
        .collect()
}

impl_value_serde!(ExprSpec);

fn binary_op_name(op: crate::ast::BinaryOp) -> &'static str {
    use crate::ast::BinaryOp;
    match op {
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Mod => "mod",
        BinaryOp::Eq => "=",
        BinaryOp::Neq => "!=",
        BinaryOp::Lt => "<",
        BinaryOp::Lte => "<=",
        BinaryOp::Gt => ">",
        BinaryOp::Gte => ">=",
        BinaryOp::And => "and",
        BinaryOp::Or => "or",
    }
}

fn unary_op_name(op: crate::ast::UnaryOp) -> &'static str {
    use crate::ast::UnaryOp;
    match op {
        UnaryOp::Not => "not",
        UnaryOp::Neg => "neg",
    }
}

// ---------------------------------------------------------------------------
// Patterns
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PayloadPatternSpec {
    Wildcard,
    Binding(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum PatternSpec {
    Wildcard,
    Binding(String),
    Int(i64),
    Bool(bool),
    Str(String),
    None,
    Some {
        binding: PayloadPatternSpec,
    },
    Ok {
        binding: PayloadPatternSpec,
    },
    Err {
        binding: PayloadPatternSpec,
    },
    EnumVariant {
        enum_name: String,
        variant: String,
        payload: Option<PayloadPatternSpec>,
    },
}

fn payload_from_pattern(pattern: &PayloadPattern) -> PayloadPatternSpec {
    match pattern {
        PayloadPattern::Wildcard(_) => PayloadPatternSpec::Wildcard,
        PayloadPattern::Binding(name, _) => PayloadPatternSpec::Binding(name.clone()),
    }
}

fn payload_to_string(payload: &PayloadPatternSpec) -> String {
    match payload {
        PayloadPatternSpec::Wildcard => "_".to_string(),
        PayloadPatternSpec::Binding(name) => name.clone(),
    }
}

fn parse_payload_spec(value: &Value, kind: &str) -> Result<PayloadPatternSpec, String> {
    match value.get("binding") {
        Some(Value::String(name)) => {
            if name == "_" {
                Ok(PayloadPatternSpec::Wildcard)
            } else {
                Ok(PayloadPatternSpec::Binding(name.clone()))
            }
        }
        None | Some(Value::Null) => Err(format!("'{kind}' pattern requires 'binding'")),
        _ => Err(format!("'{kind}' pattern binding must be a string")),
    }
}

impl PatternSpec {
    pub fn from_ast(pattern: &Pattern) -> Self {
        match pattern {
            Pattern::Wildcard(_) => PatternSpec::Wildcard,
            Pattern::Binding(name, _) => PatternSpec::Binding(name.clone()),
            Pattern::Int(value, _) => PatternSpec::Int(*value),
            Pattern::Bool(value, _) => PatternSpec::Bool(*value),
            Pattern::Str(value, _) => PatternSpec::Str(value.clone()),
            Pattern::None(_) => PatternSpec::None,
            Pattern::Some { inner, .. } => PatternSpec::Some {
                binding: payload_from_pattern(inner),
            },
            Pattern::Ok { inner, .. } => PatternSpec::Ok {
                binding: payload_from_pattern(inner),
            },
            Pattern::Err { inner, .. } => PatternSpec::Err {
                binding: payload_from_pattern(inner),
            },
            Pattern::EnumVariant {
                enum_name,
                variant,
                payload,
                ..
            } => PatternSpec::EnumVariant {
                enum_name: enum_name.clone(),
                variant: variant.clone(),
                payload: payload.as_ref().map(payload_from_pattern),
            },
        }
    }

    pub fn to_json_value(&self) -> Value {
        match self {
            PatternSpec::Int(value) => Value::Number((*value).into()),
            PatternSpec::Bool(value) => Value::Bool(*value),
            PatternSpec::Str(value) => Value::String(value.clone()),
            PatternSpec::Wildcard => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("wildcard".to_string()));
                Value::Object(map)
            }
            PatternSpec::Binding(name) => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("binding".to_string()));
                map.insert("name".to_string(), Value::String(name.clone()));
                Value::Object(map)
            }
            PatternSpec::None => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("none".to_string()));
                Value::Object(map)
            }
            PatternSpec::Some { binding }
            | PatternSpec::Ok { binding }
            | PatternSpec::Err { binding } => {
                let kind = match self {
                    PatternSpec::Some { .. } => "some",
                    PatternSpec::Ok { .. } => "ok",
                    PatternSpec::Err { .. } => "err",
                    _ => unreachable!(),
                };
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String(kind.to_string()));
                map.insert(
                    "binding".to_string(),
                    Value::String(payload_to_string(binding)),
                );
                Value::Object(map)
            }
            PatternSpec::EnumVariant {
                enum_name,
                variant,
                payload,
            } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("enum".to_string()));
                map.insert("enum".to_string(), Value::String(enum_name.clone()));
                map.insert("variant".to_string(), Value::String(variant.clone()));
                if let Some(payload) = payload {
                    map.insert(
                        "binding".to_string(),
                        Value::String(payload_to_string(payload)),
                    );
                }
                Value::Object(map)
            }
        }
    }

    pub fn from_json_value(value: &Value) -> Result<Self, String> {
        match value {
            Value::Number(number) => number
                .as_i64()
                .map(PatternSpec::Int)
                .ok_or_else(|| "pattern integer must be an integer".to_string()),
            Value::Bool(value) => Ok(PatternSpec::Bool(*value)),
            Value::String(value) => Ok(PatternSpec::Str(value.clone())),
            Value::Object(map) => {
                let kind = map
                    .get("kind")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "pattern object requires a string 'kind'".to_string())?;
                match kind {
                    "wildcard" => Ok(PatternSpec::Wildcard),
                    "binding" => Ok(PatternSpec::Binding(
                        expect_string(value, "name")?.to_string(),
                    )),
                    "none" => Ok(PatternSpec::None),
                    "some" => Ok(PatternSpec::Some {
                        binding: parse_payload_spec(value, "some")?,
                    }),
                    "ok" => Ok(PatternSpec::Ok {
                        binding: parse_payload_spec(value, "ok")?,
                    }),
                    "err" => Ok(PatternSpec::Err {
                        binding: parse_payload_spec(value, "err")?,
                    }),
                    "enum" => {
                        let payload = match map.get("binding") {
                            Some(Value::String(name)) => {
                                if name == "_" {
                                    Some(PayloadPatternSpec::Wildcard)
                                } else {
                                    Some(PayloadPatternSpec::Binding(name.clone()))
                                }
                            }
                            Some(Value::Null) | None => None,
                            _ => {
                                return Err(
                                    "enum pattern 'binding' must be a string or null".to_string()
                                );
                            }
                        };
                        Ok(PatternSpec::EnumVariant {
                            enum_name: expect_string(value, "enum")?.to_string(),
                            variant: expect_string(value, "variant")?.to_string(),
                            payload,
                        })
                    }
                    other => Err(format!("unknown pattern kind '{other}'")),
                }
            }
            _ => Err("pattern must be a scalar or an object with 'kind'".to_string()),
        }
    }
}

impl_value_serde!(PatternSpec);

// ---------------------------------------------------------------------------
// Statements
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StmtMatchArmSpec {
    pub pattern: PatternSpec,
    pub body: StmtSpec,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StmtSpec {
    Do {
        statements: Vec<StmtSpec>,
    },
    Set {
        target: String,
        value: ExprSpec,
    },
    Await {
        expr: ExprSpec,
    },
    Animate {
        node_id: String,
    },
    Navigate {
        screen: String,
        args: Vec<ExprSpec>,
    },
    Replace {
        screen: String,
        args: Vec<ExprSpec>,
    },
    Back,
    If {
        cond: ExprSpec,
        then_branch: Box<StmtSpec>,
        else_branch: Option<Box<StmtSpec>>,
    },
    Let {
        bindings: Vec<BindingSpec>,
        body: Box<StmtSpec>,
    },
    Match {
        scrutinee: ExprSpec,
        arms: Vec<StmtMatchArmSpec>,
    },
    Expr(ExprSpec),
}

impl StmtSpec {
    pub fn from_ast(stmt: &Stmt) -> Self {
        match stmt {
            Stmt::Do { stmts, .. } => StmtSpec::Do {
                statements: stmts.iter().map(StmtSpec::from_ast).collect(),
            },
            Stmt::Set { target, value, .. } => StmtSpec::Set {
                target: target.clone(),
                value: ExprSpec::from_ast(value),
            },
            Stmt::Await { expr, .. } => StmtSpec::Await {
                expr: ExprSpec::from_ast(expr),
            },
            Stmt::Animate { node_id, .. } => StmtSpec::Animate {
                node_id: node_id.clone(),
            },
            Stmt::Navigate { screen, args, .. } => StmtSpec::Navigate {
                screen: screen.clone(),
                args: args.iter().map(ExprSpec::from_ast).collect(),
            },
            Stmt::Replace { screen, args, .. } => StmtSpec::Replace {
                screen: screen.clone(),
                args: args.iter().map(ExprSpec::from_ast).collect(),
            },
            Stmt::Back { .. } => StmtSpec::Back,
            Stmt::If {
                cond,
                then_branch,
                else_branch,
                ..
            } => StmtSpec::If {
                cond: ExprSpec::from_ast(cond),
                then_branch: Box::new(StmtSpec::from_ast(then_branch)),
                else_branch: else_branch
                    .as_deref()
                    .map(|branch| Box::new(StmtSpec::from_ast(branch))),
            },
            Stmt::Let { bindings, body, .. } => StmtSpec::Let {
                bindings: bindings
                    .iter()
                    .map(|b| BindingSpec {
                        name: b.name.clone(),
                        value: ExprSpec::from_ast(&b.value),
                    })
                    .collect(),
                body: Box::new(StmtSpec::from_ast(body)),
            },
            Stmt::Match {
                scrutinee, arms, ..
            } => StmtSpec::Match {
                scrutinee: ExprSpec::from_ast(scrutinee),
                arms: arms
                    .iter()
                    .map(|arm| StmtMatchArmSpec {
                        pattern: PatternSpec::from_ast(&arm.pattern),
                        body: StmtSpec::from_ast(&arm.body),
                    })
                    .collect(),
            },
            Stmt::Expr(expr) => StmtSpec::Expr(ExprSpec::from_ast(expr)),
        }
    }

    pub fn to_json_value(&self) -> Value {
        match self {
            StmtSpec::Do { statements } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("do".to_string()));
                map.insert(
                    "statements".to_string(),
                    Value::Array(statements.iter().map(StmtSpec::to_json_value).collect()),
                );
                Value::Object(map)
            }
            StmtSpec::Set { target, value } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("set".to_string()));
                map.insert("target".to_string(), Value::String(target.clone()));
                map.insert("value".to_string(), value.to_json_value());
                Value::Object(map)
            }
            StmtSpec::Await { expr } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("await".to_string()));
                map.insert("expr".to_string(), expr.to_json_value());
                Value::Object(map)
            }
            StmtSpec::Animate { node_id } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("animate".to_string()));
                map.insert("node".to_string(), Value::String(node_id.clone()));
                Value::Object(map)
            }
            StmtSpec::Navigate { screen, args } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("navigate".to_string()));
                map.insert("screen".to_string(), Value::String(screen.clone()));
                if !args.is_empty() {
                    map.insert(
                        "args".to_string(),
                        Value::Array(args.iter().map(ExprSpec::to_json_value).collect()),
                    );
                }
                Value::Object(map)
            }
            StmtSpec::Replace { screen, args } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("replace".to_string()));
                map.insert("screen".to_string(), Value::String(screen.clone()));
                if !args.is_empty() {
                    map.insert(
                        "args".to_string(),
                        Value::Array(args.iter().map(ExprSpec::to_json_value).collect()),
                    );
                }
                Value::Object(map)
            }
            StmtSpec::Back => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("back".to_string()));
                Value::Object(map)
            }
            StmtSpec::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("if".to_string()));
                map.insert("cond".to_string(), cond.to_json_value());
                map.insert("then".to_string(), then_branch.to_json_value());
                if let Some(else_branch) = else_branch {
                    map.insert("else".to_string(), else_branch.to_json_value());
                }
                Value::Object(map)
            }
            StmtSpec::Let { bindings, body } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("let".to_string()));
                map.insert(
                    "bindings".to_string(),
                    Value::Array(
                        bindings
                            .iter()
                            .map(|b| {
                                let mut item = Map::new();
                                item.insert("name".to_string(), Value::String(b.name.clone()));
                                item.insert("value".to_string(), b.value.to_json_value());
                                Value::Object(item)
                            })
                            .collect(),
                    ),
                );
                map.insert("body".to_string(), body.to_json_value());
                Value::Object(map)
            }
            StmtSpec::Match { scrutinee, arms } => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("match".to_string()));
                map.insert("scrutinee".to_string(), scrutinee.to_json_value());
                map.insert(
                    "arms".to_string(),
                    Value::Array(
                        arms.iter()
                            .map(|arm| {
                                let mut item = Map::new();
                                item.insert("pattern".to_string(), arm.pattern.to_json_value());
                                item.insert("body".to_string(), arm.body.to_json_value());
                                Value::Object(item)
                            })
                            .collect(),
                    ),
                );
                Value::Object(map)
            }
            StmtSpec::Expr(expr) => {
                let mut map = Map::new();
                map.insert("kind".to_string(), Value::String("expr".to_string()));
                map.insert("expr".to_string(), expr.to_json_value());
                Value::Object(map)
            }
        }
    }

    pub fn from_json_value(value: &Value) -> Result<Self, String> {
        if let Value::Array(items) = value {
            let statements = items
                .iter()
                .map(StmtSpec::from_json_value)
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(StmtSpec::Do { statements });
        }
        if let Value::Object(map) = value
            && let Some(kind) = map.get("kind").and_then(Value::as_str)
        {
            match kind {
                "do" => {
                    let statements = expect_array(value, "statements")?
                        .iter()
                        .map(StmtSpec::from_json_value)
                        .collect::<Result<Vec<_>, _>>()?;
                    return Ok(StmtSpec::Do { statements });
                }
                "set" => {
                    return Ok(StmtSpec::Set {
                        target: expect_string(value, "target")?.to_string(),
                        value: ExprSpec::from_json_value(
                            map.get("value")
                                .ok_or_else(|| "'set' statement requires 'value'".to_string())?,
                        )?,
                    });
                }
                "await" => {
                    return Ok(StmtSpec::Await {
                        expr: ExprSpec::from_json_value(
                            map.get("expr")
                                .ok_or_else(|| "'await' requires 'expr'".to_string())?,
                        )?,
                    });
                }
                "animate" => {
                    let node_id = map
                        .get("node")
                        .or_else(|| map.get("node_id"))
                        .and_then(Value::as_str)
                        .ok_or_else(|| "'animate' statement requires string 'node'".to_string())?;
                    return Ok(StmtSpec::Animate {
                        node_id: node_id.to_string(),
                    });
                }
                "navigate" | "replace" => {
                    let screen = map
                        .get("screen")
                        .or_else(|| map.get("target"))
                        .and_then(Value::as_str)
                        .ok_or_else(|| format!("'{kind}' statement requires string 'screen'"))?
                        .to_string();
                    let args = match map.get("args") {
                        Some(Value::Array(items)) => items
                            .iter()
                            .map(ExprSpec::from_json_value)
                            .collect::<Result<Vec<_>, _>>()?,
                        Some(Value::Null) | None => Vec::new(),
                        Some(_) => {
                            return Err(format!(
                                "'{kind}' statement 'args' must be an array of expressions"
                            ));
                        }
                    };
                    return Ok(if kind == "navigate" {
                        StmtSpec::Navigate { screen, args }
                    } else {
                        StmtSpec::Replace { screen, args }
                    });
                }
                "back" => {
                    return Ok(StmtSpec::Back);
                }
                "if" => {
                    let cond = ExprSpec::from_json_value(
                        map.get("cond")
                            .ok_or_else(|| "'if' statement requires 'cond'".to_string())?,
                    )?;
                    let then_branch = Box::new(StmtSpec::from_json_value(
                        map.get("then")
                            .ok_or_else(|| "'if' statement requires 'then'".to_string())?,
                    )?);
                    let else_branch = match map.get("else") {
                        Some(v) if !v.is_null() => Some(Box::new(StmtSpec::from_json_value(v)?)),
                        _ => None,
                    };
                    return Ok(StmtSpec::If {
                        cond,
                        then_branch,
                        else_branch,
                    });
                }
                "let" => {
                    return Ok(StmtSpec::Let {
                        bindings: parse_bindings(value, "bindings")?,
                        body: Box::new(StmtSpec::from_json_value(
                            map.get("body")
                                .ok_or_else(|| "'let' statement requires 'body'".to_string())?,
                        )?),
                    });
                }
                "match" => {
                    let scrutinee =
                        ExprSpec::from_json_value(map.get("scrutinee").ok_or_else(|| {
                            "'match' statement requires 'scrutinee'".to_string()
                        })?)?;
                    let arms = expect_array(value, "arms")?
                        .iter()
                        .map(|arm| {
                            let pattern = arm
                                .get("pattern")
                                .ok_or_else(|| "match arm requires 'pattern'".to_string())?;
                            let body = arm
                                .get("body")
                                .ok_or_else(|| "match arm requires 'body'".to_string())?;
                            Ok(StmtMatchArmSpec {
                                pattern: PatternSpec::from_json_value(pattern)?,
                                body: StmtSpec::from_json_value(body)?,
                            })
                        })
                        .collect::<Result<Vec<_>, String>>()?;
                    if arms.is_empty() {
                        return Err("'match' statement requires at least one arm".to_string());
                    }
                    return Ok(StmtSpec::Match { scrutinee, arms });
                }
                "expr" => {
                    return Ok(StmtSpec::Expr(ExprSpec::from_json_value(
                        map.get("expr")
                            .ok_or_else(|| "'expr' statement requires 'expr'".to_string())?,
                    )?));
                }
                _ => {}
            }
        }
        Ok(StmtSpec::Expr(ExprSpec::from_json_value(value)?))
    }
}

impl_value_serde!(StmtSpec);

// ---------------------------------------------------------------------------
// Property values
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct GradientStopSpec {
    pub color: crate::ast::GradientColor,
    pub position: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PropValueSpec {
    Literal(crate::ast::LiteralValue),
    TokenRef {
        category: crate::ast::TokenCategory,
        name: String,
    },
    StyleRef(String),
    IconRef(String),
    AssetRef(String),
    LinearGradient {
        angle: f64,
        stops: Vec<GradientStopSpec>,
    },
    RadialGradient {
        stops: Vec<GradientStopSpec>,
    },
    ActionCall {
        name: String,
        args: Vec<ExprSpec>,
    },
    StateBind(String),
    Expr(ExprSpec),
}

impl PropValueSpec {
    pub fn from_ast(value: &PropValue) -> Self {
        match value {
            PropValue::Literal(lit) => {
                let lit = match lit {
                    crate::ast::LiteralValue::Keyword(k) => {
                        crate::ast::LiteralValue::Keyword(k.trim_start_matches(':').to_string())
                    }
                    other => other.clone(),
                };
                PropValueSpec::Literal(lit)
            }
            PropValue::TokenRef { category, name, .. } => PropValueSpec::TokenRef {
                category: *category,
                name: name.clone(),
            },
            PropValue::StyleRef { name, .. } => PropValueSpec::StyleRef(name.clone()),
            PropValue::IconRef { name, .. } => PropValueSpec::IconRef(name.clone()),
            PropValue::AssetRef { name, .. } => PropValueSpec::AssetRef(name.clone()),
            PropValue::LinearGradient(grad) => PropValueSpec::LinearGradient {
                angle: grad.angle,
                stops: grad
                    .stops
                    .iter()
                    .map(|s| GradientStopSpec {
                        color: s.color.clone(),
                        position: s.position,
                    })
                    .collect(),
            },
            PropValue::RadialGradient(grad) => PropValueSpec::RadialGradient {
                stops: grad
                    .stops
                    .iter()
                    .map(|s| GradientStopSpec {
                        color: s.color.clone(),
                        position: s.position,
                    })
                    .collect(),
            },
            PropValue::ActionCall { name, args } => PropValueSpec::ActionCall {
                name: name.clone(),
                args: args.iter().map(ExprSpec::from_ast).collect(),
            },
            PropValue::StateBind { name } => PropValueSpec::StateBind(name.clone()),
            PropValue::Expr { expr, .. } => PropValueSpec::Expr(ExprSpec::from_ast(expr)),
        }
    }

    pub fn to_json_value(&self) -> Value {
        match self {
            PropValueSpec::Literal(lit) => match lit {
                crate::ast::LiteralValue::Str(s) => {
                    if s.starts_with(':') {
                        let mut map = Map::new();
                        map.insert("kind".to_string(), Value::String("string".to_string()));
                        map.insert("value".to_string(), Value::String(s.clone()));
                        Value::Object(map)
                    } else {
                        Value::String(s.clone())
                    }
                }
                crate::ast::LiteralValue::Int(i) => Value::Number((*i).into()),
                crate::ast::LiteralValue::Float(f) => number_value(*f),
                crate::ast::LiteralValue::Percent(f) => {
                    Value::String(format!("{}%", format_number(*f)))
                }
                crate::ast::LiteralValue::Bool(b) => Value::Bool(*b),
                crate::ast::LiteralValue::Keyword(k) => {
                    let trimmed = k.trim_start_matches(':');
                    Value::String(format!(":{trimmed}"))
                }
            },
            PropValueSpec::TokenRef { category, name } => {
                let category = match category {
                    crate::ast::TokenCategory::Color => "color",
                    crate::ast::TokenCategory::Space => "space",
                    crate::ast::TokenCategory::Radius => "radius",
                };
                Value::String(format!(":{category}/{name}"))
            }
            PropValueSpec::StyleRef(name) => {
                let name = name.trim_start_matches(':').trim_start_matches("style/");
                Value::String(format!(":style/{name}"))
            }
            PropValueSpec::IconRef(name) => {
                let name = name.trim_start_matches(':').trim_start_matches("icon/");
                Value::String(format!(":icon/{name}"))
            }
            PropValueSpec::AssetRef(name) => {
                let name = name.trim_start_matches(':').trim_start_matches("asset/");
                Value::String(format!(":asset/{name}"))
            }
            PropValueSpec::LinearGradient { angle, stops } => {
                let mut map = Map::new();
                map.insert(
                    "kind".to_string(),
                    Value::String("linear_gradient".to_string()),
                );
                map.insert("angle".to_string(), number_value(*angle));
                let stop_vals: Vec<Value> = stops
                    .iter()
                    .map(|s| {
                        let color_str = match &s.color {
                            crate::ast::GradientColor::Hex(hex) => hex.clone(),
                            crate::ast::GradientColor::Token { raw, .. } => raw.clone(),
                        };
                        if let Some(pos) = s.position {
                            let mut sm = Map::new();
                            sm.insert("color".to_string(), Value::String(color_str));
                            sm.insert("position".to_string(), number_value(pos));
                            Value::Object(sm)
                        } else {
                            Value::String(color_str)
                        }
                    })
                    .collect();
                map.insert("stops".to_string(), Value::Array(stop_vals));
                Value::Object(map)
            }
            PropValueSpec::RadialGradient { stops } => {
                let mut map = Map::new();
                map.insert(
                    "kind".to_string(),
                    Value::String("radial_gradient".to_string()),
                );
                let stop_vals: Vec<Value> = stops
                    .iter()
                    .map(|s| {
                        let color_str = match &s.color {
                            crate::ast::GradientColor::Hex(hex) => hex.clone(),
                            crate::ast::GradientColor::Token { raw, .. } => raw.clone(),
                        };
                        if let Some(pos) = s.position {
                            let mut sm = Map::new();
                            sm.insert("color".to_string(), Value::String(color_str));
                            sm.insert("position".to_string(), number_value(pos));
                            Value::Object(sm)
                        } else {
                            Value::String(color_str)
                        }
                    })
                    .collect();
                map.insert("stops".to_string(), Value::Array(stop_vals));
                Value::Object(map)
            }
            PropValueSpec::ActionCall { name, args } => {
                let mut map = Map::new();
                map.insert("action".to_string(), Value::String(name.clone()));
                map.insert(
                    "args".to_string(),
                    Value::Array(args.iter().map(ExprSpec::to_json_value).collect()),
                );
                Value::Object(map)
            }
            PropValueSpec::StateBind(name) => {
                let mut map = Map::new();
                map.insert("bind".to_string(), Value::String(name.clone()));
                Value::Object(map)
            }
            PropValueSpec::Expr(expr) => expr.to_json_value(),
        }
    }

    pub fn from_json_value(value: &Value) -> Result<Self, String> {
        match value {
            Value::String(raw) => {
                if let Some(number) = raw.strip_suffix('%')
                    && let Ok(value) = number.trim().parse::<f64>()
                    && value.is_finite()
                {
                    return Ok(PropValueSpec::Literal(crate::ast::LiteralValue::Percent(
                        value,
                    )));
                }
                if let Some(kw) = raw.strip_prefix(':') {
                    if kw.is_empty() {
                        return Err("keyword value cannot be empty".to_string());
                    }
                    if let Some((cat, name)) = kw.split_once('/') {
                        match cat {
                            "color" | "space" | "radius" if !name.is_empty() => {
                                let category = match cat {
                                    "color" => crate::ast::TokenCategory::Color,
                                    "space" => crate::ast::TokenCategory::Space,
                                    "radius" => crate::ast::TokenCategory::Radius,
                                    _ => unreachable!(),
                                };
                                return Ok(PropValueSpec::TokenRef {
                                    category,
                                    name: name.to_string(),
                                });
                            }
                            "icon" if !name.is_empty() => {
                                return Ok(PropValueSpec::IconRef(name.to_string()));
                            }
                            "asset" if !name.is_empty() => {
                                return Ok(PropValueSpec::AssetRef(name.to_string()));
                            }
                            "style" if !name.is_empty() => {
                                return Ok(PropValueSpec::StyleRef(
                                    name.trim_start_matches("style/").to_string(),
                                ));
                            }
                            _ => {}
                        }
                    }
                    Ok(PropValueSpec::Literal(crate::ast::LiteralValue::Keyword(
                        kw.to_string(),
                    )))
                } else {
                    Ok(PropValueSpec::Literal(crate::ast::LiteralValue::Str(
                        raw.clone(),
                    )))
                }
            }
            Value::Bool(b) => Ok(PropValueSpec::Literal(crate::ast::LiteralValue::Bool(*b))),
            Value::Number(number) => {
                if let Some(i) = number.as_i64() {
                    Ok(PropValueSpec::Literal(crate::ast::LiteralValue::Int(i)))
                } else if let Some(f) = number.as_f64() {
                    Ok(PropValueSpec::Literal(crate::ast::LiteralValue::Float(f)))
                } else {
                    Err(format!("unsupported number '{number}'"))
                }
            }
            Value::Object(map) => {
                if map.get("kind").and_then(Value::as_str) == Some("linear_gradient") {
                    let angle = map
                        .get("angle")
                        .and_then(Value::as_f64)
                        .unwrap_or(180.0);
                    let stops_arr = map
                        .get("stops")
                        .and_then(Value::as_array)
                        .ok_or_else(|| "'linear_gradient' requires 'stops' array".to_string())?;
                    let mut stops = Vec::with_capacity(stops_arr.len());
                    for item in stops_arr {
                        let (color_str, position) = match item {
                            Value::String(s) => (s.as_str(), None),
                            Value::Object(sm) => {
                                let c = sm
                                    .get("color")
                                    .and_then(Value::as_str)
                                    .ok_or_else(|| {
                                        "gradient stop object requires string 'color'".to_string()
                                    })?;
                                let p = sm.get("position").and_then(Value::as_f64);
                                (c, p)
                            }
                            _ => {
                                return Err(
                                    "gradient stop must be a color string or {color, position} object"
                                        .to_string(),
                                );
                            }
                        };
                        let color = if let Some(rest) = color_str.strip_prefix(":color/") {
                            crate::ast::GradientColor::Token {
                                name: rest.to_string(),
                                raw: color_str.to_string(),
                            }
                        } else {
                            crate::ast::GradientColor::Hex(color_str.to_string())
                        };
                        stops.push(GradientStopSpec { color, position });
                    }
                    return Ok(PropValueSpec::LinearGradient { angle, stops });
                }
                if map.get("kind").and_then(Value::as_str) == Some("radial_gradient") {
                    let stops_arr = map
                        .get("stops")
                        .and_then(Value::as_array)
                        .ok_or_else(|| "'radial_gradient' requires 'stops' array".to_string())?;
                    let mut stops = Vec::with_capacity(stops_arr.len());
                    for item in stops_arr {
                        let (color_str, position) = match item {
                            Value::String(s) => (s.as_str(), None),
                            Value::Object(sm) => {
                                let c = sm
                                    .get("color")
                                    .and_then(Value::as_str)
                                    .ok_or_else(|| {
                                        "gradient stop object requires string 'color'".to_string()
                                    })?;
                                let p = sm.get("position").and_then(Value::as_f64);
                                (c, p)
                            }
                            _ => {
                                return Err(
                                    "gradient stop must be a color string or {color, position} object"
                                        .to_string(),
                                );
                            }
                        };
                        let color = if let Some(rest) = color_str.strip_prefix(":color/") {
                            crate::ast::GradientColor::Token {
                                name: rest.to_string(),
                                raw: color_str.to_string(),
                            }
                        } else {
                            crate::ast::GradientColor::Hex(color_str.to_string())
                        };
                        stops.push(GradientStopSpec { color, position });
                    }
                    return Ok(PropValueSpec::RadialGradient { stops });
                }
                if let Some(bind) = map.get("bind") {
                    let name = bind
                        .as_str()
                        .ok_or_else(|| "'bind' must be a state name string".to_string())?;
                    return Ok(PropValueSpec::StateBind(name.to_string()));
                }
                if let Some(action) = map.get("action") {
                    let name = action
                        .as_str()
                        .ok_or_else(|| "'action' must be a string".to_string())?;
                    let args = match map.get("args") {
                        Some(Value::Array(items)) => items
                            .iter()
                            .map(ExprSpec::from_json_value)
                            .collect::<Result<Vec<_>, _>>()?,
                        Some(Value::Null) | None => Vec::new(),
                        Some(_) => return Err("'args' must be an array".to_string()),
                    };
                    return Ok(PropValueSpec::ActionCall {
                        name: name.to_string(),
                        args,
                    });
                }
                if map.get("kind").and_then(Value::as_str) == Some("string") {
                    let value = map
                        .get("value")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "'string' value requires a string 'value'".to_string())?;
                    return Ok(PropValueSpec::Literal(crate::ast::LiteralValue::Str(
                        value.to_string(),
                    )));
                }
                Ok(PropValueSpec::Expr(ExprSpec::from_json_value(value)?))
            }
            Value::Null => Err("property value cannot be null".to_string()),
            Value::Array(_) => Err(
                "property value cannot be an array; use an expression object with 'kind'"
                    .to_string(),
            ),
        }
    }
}

impl_value_serde!(PropValueSpec);

// ---------------------------------------------------------------------------
// Declarations and view nodes
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FnSpec {
    pub name: String,
    #[serde(default)]
    pub params: Vec<ParamSpec>,
    pub return_type: TypeSpec,
    pub body: ExprSpec,
}

impl FnSpec {
    pub fn from_ast(decl: &FnDecl) -> Self {
        FnSpec {
            name: decl.name.clone(),
            params: decl
                .params
                .iter()
                .map(|p| ParamSpec {
                    name: p.name.clone(),
                    ty: Some(TypeSpec::from_ast(&p.ty)),
                })
                .collect(),
            return_type: TypeSpec::from_ast(&decl.ret_ty),
            body: ExprSpec::from_ast(&decl.body),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionSpec {
    pub name: String,
    #[serde(default)]
    pub params: Vec<ParamSpec>,
    pub body: StmtSpec,
}

impl ActionSpec {
    pub fn from_ast(decl: &ActionDecl) -> Self {
        ActionSpec {
            name: decl.name.clone(),
            params: decl
                .params
                .iter()
                .map(|p| ParamSpec {
                    name: p.name.clone(),
                    ty: p.ty.as_ref().map(TypeSpec::from_ast),
                })
                .collect(),
            body: StmtSpec::from_ast(&decl.body),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateSpec {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: TypeSpec,
    pub initial: ExprSpec,
}

impl StateSpec {
    pub fn from_ast(decl: &StateDecl) -> Self {
        StateSpec {
            name: decl.name.clone(),
            ty: TypeSpec::from_ast(&decl.ty),
            initial: ExprSpec::from_ast(&decl.init),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DerivedSpec {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: TypeSpec,
    pub expr: ExprSpec,
}

impl DerivedSpec {
    pub fn from_ast(decl: &DerivedDecl) -> Self {
        DerivedSpec {
            name: decl.name.clone(),
            ty: TypeSpec::from_ast(&decl.ty),
            expr: ExprSpec::from_ast(&decl.expr),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordFieldSpec {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: TypeSpec,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordSpec {
    pub name: String,
    #[serde(default)]
    pub fields: Vec<RecordFieldSpec>,
}

impl RecordSpec {
    pub fn from_ast(decl: &RecordDecl) -> Self {
        RecordSpec {
            name: decl.name.clone(),
            fields: decl
                .fields
                .iter()
                .map(|f| RecordFieldSpec {
                    name: f.name.clone(),
                    ty: TypeSpec::from_ast(&f.ty),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnumVariantSpec {
    pub name: String,
    #[serde(default, rename = "payload", skip_serializing_if = "Option::is_none")]
    pub payload: Option<TypeSpec>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnumSpec {
    pub name: String,
    #[serde(default)]
    pub variants: Vec<EnumVariantSpec>,
}

impl EnumSpec {
    pub fn from_ast(decl: &EnumDecl) -> Self {
        EnumSpec {
            name: decl.name.clone(),
            variants: decl
                .variants
                .iter()
                .map(|v| EnumVariantSpec {
                    name: v.name.clone(),
                    payload: v.payload.as_ref().map(TypeSpec::from_ast),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StyleSpec {
    pub name: String,
    #[serde(default)]
    pub props: BTreeMap<String, PropValueSpec>,
}

impl StyleSpec {
    pub fn from_ast(decl: &StyleDef) -> Self {
        StyleSpec {
            name: decl.name.clone(),
            props: decl
                .props
                .iter()
                .map(|p| (p.name.clone(), PropValueSpec::from_ast(&p.value)))
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColorTokenSpec {
    pub name: String,
    pub light: String,
    pub dark: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NumberTokenSpec {
    pub name: String,
    pub value: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TokensSpec {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<ColorTokenSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spaces: Vec<NumberTokenSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub radii: Vec<NumberTokenSpec>,
}

impl TokensSpec {
    pub fn is_empty(&self) -> bool {
        self.colors.is_empty() && self.spaces.is_empty() && self.radii.is_empty()
    }

    pub fn from_ast(tokens: &Tokens) -> Self {
        TokensSpec {
            colors: tokens
                .colors
                .iter()
                .map(|c| ColorTokenSpec {
                    name: c.name.clone(),
                    light: c.light.clone(),
                    dark: c.dark.clone(),
                })
                .collect(),
            spaces: tokens
                .spaces
                .iter()
                .map(|t| NumberTokenSpec {
                    name: t.name.clone(),
                    value: t.value,
                })
                .collect(),
            radii: tokens
                .radii
                .iter()
                .map(|t| NumberTokenSpec {
                    name: t.name.clone(),
                    value: t.value,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForSpec {
    pub item: String,
    pub items: ExprSpec,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<ExprSpec>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeStateSpec {
    pub name: String,
    pub when: ExprSpec,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, PropValueSpec>,
}

impl NodeStateSpec {
    pub fn from_ast(state: &ViewStateOverride) -> Self {
        NodeStateSpec {
            name: state.name.clone(),
            when: ExprSpec::from_ast(&state.condition),
            props: state
                .props
                .iter()
                .map(|p| (p.name.clone(), PropValueSpec::from_ast(&p.value)))
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub kind: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, PropValueSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<NodeStateSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<ExprSpec>,
    #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
    pub for_loop: Option<ForSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<NodeSpec>,
}

impl NodeSpec {
    pub fn from_ast(node: &ViewNode) -> Self {
        if let Some(instance) = node.instance.as_deref() {
            let mut props = BTreeMap::new();
            for arg in &instance.args {
                if arg.explicit {
                    props.insert(arg.name.clone(), PropValueSpec::from_ast(&arg.value));
                }
            }
            for prop in &instance.overrides {
                props.insert(prop.name.clone(), PropValueSpec::from_ast(&prop.value));
            }
            return NodeSpec {
                id: node.id.clone(),
                kind: instance.component.clone(),
                props,
                states: Vec::new(),
                condition: None,
                for_loop: None,
                children: instance
                    .slot_children
                    .iter()
                    .map(NodeSpec::from_ast)
                    .collect(),
            };
        }
        NodeSpec {
            id: node.id.clone(),
            kind: if node.is_slot {
                "slot".to_string()
            } else {
                node.kind.as_str().to_string()
            },
            props: node
                .props
                .iter()
                .map(|p| (p.name.clone(), PropValueSpec::from_ast(&p.value)))
                .collect(),
            states: node.states.iter().map(NodeStateSpec::from_ast).collect(),
            condition: node.condition.as_ref().map(ExprSpec::from_ast),
            for_loop: node.for_loop.as_ref().map(|fl| ForSpec {
                item: fl.item_name.clone(),
                items: ExprSpec::from_ast(&fl.items),
                key: fl.key.as_ref().map(ExprSpec::from_ast),
            }),
            children: node.children.iter().map(NodeSpec::from_ast).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TickSpec {
    #[serde(default, alias = "every", skip_serializing_if = "Option::is_none")]
    pub every_ms: Option<f64>,
    #[serde(default, alias = "once", skip_serializing_if = "Option::is_none")]
    pub once_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<ExprSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<ExprSpec>,
    pub action: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<ExprSpec>,
}

impl TickSpec {
    pub fn from_ast(decl: &TickDecl) -> Self {
        let (every_ms, once_ms) = match decl.mode {
            crate::ast::TickMode::Every => (Some(decl.interval_ms), None),
            crate::ast::TickMode::Once => (None, Some(decl.interval_ms)),
        };
        TickSpec {
            every_ms,
            once_ms,
            when: decl.when.as_ref().map(ExprSpec::from_ast),
            key: decl.key.as_ref().map(ExprSpec::from_ast),
            action: decl.action.clone(),
            args: decl.args.iter().map(ExprSpec::from_ast).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScreenHookSpec {
    pub action: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<ExprSpec>,
}

impl ScreenHookSpec {
    pub fn from_ast(decl: &ScreenHookDecl) -> Self {
        ScreenHookSpec {
            action: decl.action.clone(),
            args: decl.args.iter().map(ExprSpec::from_ast).collect(),
        }
    }
}

fn deserialize_screen_hooks<'de, D>(deserializer: D) -> Result<Vec<ScreenHookSpec>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    match value {
        Value::Null => Ok(Vec::new()),
        Value::String(action) => Ok(vec![ScreenHookSpec {
            action,
            args: Vec::new(),
        }]),
        Value::Object(_) => {
            let hook: ScreenHookSpec =
                serde_json::from_value(value).map_err(serde::de::Error::custom)?;
            Ok(vec![hook])
        }
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Value::String(action) => out.push(ScreenHookSpec {
                        action,
                        args: Vec::new(),
                    }),
                    other => {
                        let hook: ScreenHookSpec =
                            serde_json::from_value(other).map_err(serde::de::Error::custom)?;
                        out.push(hook);
                    }
                }
            }
            Ok(out)
        }
        other => Err(serde::de::Error::custom(format!(
            "expected screen hook array, object, or action name string, got {other}"
        ))),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScreenChangeHookSpec {
    pub watch: ExprSpec,
    pub action: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<ExprSpec>,
}

impl ScreenChangeHookSpec {
    pub fn from_ast(decl: &ScreenChangeHookDecl) -> Self {
        ScreenChangeHookSpec {
            watch: ExprSpec::from_ast(&decl.watch),
            action: decl.action.clone(),
            args: decl.args.iter().map(ExprSpec::from_ast).collect(),
        }
    }
}

fn deserialize_screen_change_hooks<'de, D>(
    deserializer: D,
) -> Result<Vec<ScreenChangeHookSpec>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    match value {
        Value::Null => Ok(Vec::new()),
        Value::Object(_) => {
            let hook: ScreenChangeHookSpec =
                serde_json::from_value(value).map_err(serde::de::Error::custom)?;
            Ok(vec![hook])
        }
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let hook: ScreenChangeHookSpec =
                    serde_json::from_value(item).map_err(serde::de::Error::custom)?;
                out.push(hook);
            }
            Ok(out)
        }
        other => Err(serde::de::Error::custom(format!(
            "expected on_change hook array or object, got {other}"
        ))),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScreenSpec {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<ParamSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<StateSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub derived: Vec<DerivedSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub functions: Vec<FnSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<ActionSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ticks: Vec<TickSpec>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "deserialize_screen_hooks"
    )]
    pub on_appear: Vec<ScreenHookSpec>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "deserialize_screen_hooks"
    )]
    pub on_disappear: Vec<ScreenHookSpec>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "deserialize_screen_change_hooks"
    )]
    pub on_change: Vec<ScreenChangeHookSpec>,
    pub view: NodeSpec,
}

impl ScreenSpec {
    pub fn from_ast(screen: &Screen) -> Self {
        ScreenSpec {
            name: screen.name.clone(),
            params: screen
                .params
                .iter()
                .map(|p| ParamSpec {
                    name: p.name.clone(),
                    ty: Some(TypeSpec::from_ast(&p.ty)),
                })
                .collect(),
            states: screen.states.iter().map(StateSpec::from_ast).collect(),
            derived: screen.derived.iter().map(DerivedSpec::from_ast).collect(),
            functions: screen.functions.iter().map(FnSpec::from_ast).collect(),
            actions: screen.actions.iter().map(ActionSpec::from_ast).collect(),
            ticks: screen.ticks.iter().map(TickSpec::from_ast).collect(),
            on_appear: screen
                .on_appear
                .iter()
                .map(ScreenHookSpec::from_ast)
                .collect(),
            on_disappear: screen
                .on_disappear
                .iter()
                .map(ScreenHookSpec::from_ast)
                .collect(),
            on_change: screen
                .on_change
                .iter()
                .map(ScreenChangeHookSpec::from_ast)
                .collect(),
            view: NodeSpec::from_ast(&screen.view),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComponentParamSpec {
    pub name: String,
    #[serde(
        rename = "type",
        serialize_with = "serialize_component_param_kind",
        deserialize_with = "deserialize_component_param_kind"
    )]
    pub kind: ComponentParamKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<PropValueSpec>,
}

fn component_param_kind_to_json(kind: &ComponentParamKind) -> Value {
    match kind {
        ComponentParamKind::Value(ValueType::Int) => Value::String("int".to_string()),
        ComponentParamKind::Value(ValueType::Float) => Value::String("float".to_string()),
        ComponentParamKind::Value(ValueType::Bool) => Value::String("bool".to_string()),
        ComponentParamKind::Value(ValueType::String) => Value::String("string".to_string()),
        ComponentParamKind::Value(ValueType::Unit) => Value::String("unit".to_string()),
        ComponentParamKind::Value(ValueType::Named(name)) => Value::String(name.clone()),
        ComponentParamKind::Value(other) => {
            serde_json::to_value(other).unwrap_or(Value::String("any".to_string()))
        }
        ComponentParamKind::Color => Value::String("color".to_string()),
        ComponentParamKind::Space => Value::String("space".to_string()),
        ComponentParamKind::Radius => Value::String("radius".to_string()),
        ComponentParamKind::Action => Value::String("action".to_string()),
    }
}

fn serialize_component_param_kind<S>(
    kind: &ComponentParamKind,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    component_param_kind_to_json(kind).serialize(serializer)
}

fn deserialize_component_param_kind<'de, D>(
    deserializer: D,
) -> Result<ComponentParamKind, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    component_param_kind_from_json(&value).map_err(serde::de::Error::custom)
}

pub fn component_param_kind_from_json(value: &Value) -> Result<ComponentParamKind, String> {
    match value {
        Value::String(raw) => {
            let trimmed = raw.trim().trim_start_matches(':');
            Ok(match trimmed.to_ascii_lowercase().as_str() {
                "string" => ComponentParamKind::Value(ValueType::String),
                "int" | "integer" => ComponentParamKind::Value(ValueType::Int),
                "float" | "number" => ComponentParamKind::Value(ValueType::Float),
                "bool" | "boolean" => ComponentParamKind::Value(ValueType::Bool),
                "unit" => ComponentParamKind::Value(ValueType::Unit),
                "color" => ComponentParamKind::Color,
                "space" => ComponentParamKind::Space,
                "radius" => ComponentParamKind::Radius,
                "action" => ComponentParamKind::Action,
                _ => ComponentParamKind::Value(ValueType::Named(trimmed.to_string())),
            })
        }
        other => {
            let ty: ValueType = serde_json::from_value(other.clone())
                .map_err(|err| format!("invalid component param type: {err}"))?;
            Ok(ComponentParamKind::Value(ty))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComponentSpec {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub file: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<ComponentParamSpec>,
    pub view: NodeSpec,
}

impl ComponentSpec {
    pub fn from_decl(decl: &ComponentDecl, file: &str) -> Self {
        ComponentSpec {
            name: decl.name.clone(),
            file: file.to_string(),
            params: decl
                .params
                .iter()
                .map(|param| ComponentParamSpec {
                    name: param.name.clone(),
                    kind: param.kind.clone(),
                    default: param.default.as_ref().map(PropValueSpec::from_ast),
                })
                .collect(),
            view: NodeSpec::from_ast(&decl.view),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetSpec {
    pub name: String,
    pub path: String,
}

impl AssetSpec {
    pub fn from_ast(decl: &AssetDecl) -> Self {
        AssetSpec {
            name: decl.name.clone(),
            path: decl.path.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocumentSpec {
    #[serde(rename = "app")]
    pub app_name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub imports: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<ComponentSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<AssetSpec>,
    #[serde(default, skip_serializing_if = "TokensSpec::is_empty")]
    pub tokens: TokensSpec,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<StyleSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub records: Vec<RecordSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enums: Vec<EnumSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub functions: Vec<FnSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<StateSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub derived: Vec<DerivedSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<ActionSpec>,
    pub screens: Vec<ScreenSpec>,
}

impl DocumentSpec {
    pub fn from_app(app: &App) -> Self {
        DocumentSpec {
            app_name: app.name.clone(),
            imports: Vec::new(),
            components: app
                .components
                .iter()
                .map(|decl| ComponentSpec::from_decl(decl, ""))
                .collect(),
            capabilities: app.capabilities.iter().map(|c| c.name.clone()).collect(),
            assets: app.assets.iter().map(AssetSpec::from_ast).collect(),
            tokens: TokensSpec::from_ast(&app.tokens),
            styles: app.styles.iter().map(StyleSpec::from_ast).collect(),
            records: app
                .records
                .iter()
                .filter(|record| record.span != app.span)
                .map(RecordSpec::from_ast)
                .collect(),
            enums: app
                .enums
                .iter()
                .filter(|decl| decl.span != app.span)
                .map(EnumSpec::from_ast)
                .collect(),
            functions: app.functions.iter().map(FnSpec::from_ast).collect(),
            states: app.states.iter().map(StateSpec::from_ast).collect(),
            derived: app.derived.iter().map(DerivedSpec::from_ast).collect(),
            actions: app.actions.iter().map(ActionSpec::from_ast).collect(),
            screens: app.screens.iter().map(ScreenSpec::from_ast).collect(),
        }
    }
}
