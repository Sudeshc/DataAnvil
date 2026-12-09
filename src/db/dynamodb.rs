// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::db::auth::{build_tls_connector, resolve_aws_credentials};
use crate::db::elasticsearch::parse_http_json_response;
use crate::db::sql_to_nosql::{
    doc_matches_conditions, documents_to_query_result, parse_sql_select,
};
use crate::models::{
    AuthMode, ColumnMeta, ConnectionProfile, IndexMeta, QueryResult, SchemaGraph, SslMode,
    TableMeta,
};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

type HmacSha256 = Hmac<Sha256>;

/// Native pure-Rust Amazon DynamoDB HTTP/HTTPS + AWS SigV4 (Keys / Named Profile / STS Session Token) + SQL/PartiQL driver.
pub struct DynamoDbClient {
    host: String,
    port: u16,
    region: String,
    access_key: String,
    secret_key: String,
    session_token: Option<String>,
    profile: ConnectionProfile,
    use_tls: bool,
}

impl DynamoDbClient {
    pub fn connect(
        profile: &ConnectionProfile,
        host_override: Option<&str>,
        port_override: Option<u16>,
    ) -> Result<Self, String> {
        let host = host_override.unwrap_or(&profile.host).trim().to_string();
        let port = port_override.unwrap_or(profile.port);

        let (access_key, secret_key, session_token, region) = if profile.auth.mode == AuthMode::AwsIam
            || !profile.auth.aws_profile.trim().is_empty()
            || !profile.auth.aws_session_token.trim().is_empty()
        {
            let explicit_ak = (!profile.username.trim().is_empty()).then_some(profile.username.as_str());
            let explicit_sk = (!profile.password.is_empty()).then_some(profile.password.as_str());
            let creds = resolve_aws_credentials(profile, explicit_ak, explicit_sk)?;
            (
                creds.access_key_id,
                creds.secret_access_key,
                creds.session_token,
                creds.region,
            )
        } else {
            let reg = if !profile.auth.aws_region.trim().is_empty() {
                profile.auth.aws_region.trim().to_string()
            } else if !profile.database.trim().is_empty() {
                profile.database.trim().to_string()
            } else {
                "us-east-1".to_string()
            };
            let ak = if profile.username.trim().is_empty() {
                "local".to_string()
            } else {
                profile.username.trim().to_string()
            };
            let sk = if profile.password.is_empty() {
                "local".to_string()
            } else {
                profile.password.clone()
            };
            (ak, sk, None, reg)
        };

        let use_tls = matches!(profile.ssl_mode, SslMode::Require | SslMode::VerifyCa)
            || port == 443
            || !profile.auth.ca_cert_path.trim().is_empty();

        let client = Self {
            host,
            port,
            region,
            access_key,
            secret_key,
            session_token,
            profile: profile.clone(),
            use_tls,
        };
        let _ = client.call_api("ListTables", serde_json::json!({ "Limit": 1 }))?;
        Ok(client)
    }

    fn call_api(&self, action: &str, payload: Value) -> Result<Value, String> {
        let body = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());
        let addr = format!("{}:{}", self.host, self.port);
        let sock = addr
            .to_socket_addrs()
            .map_err(|e| format!("DNS error ({}): {}", addr, e))?
            .next()
            .ok_or_else(|| format!("Could not resolve {}", addr))?;

        let tcp = TcpStream::connect_timeout(&sock, Duration::from_secs(8))
            .map_err(|e| format!("DynamoDB connect failed ({}): {}", addr, e))?;
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(15)));
        let _ = tcp.set_write_timeout(Some(Duration::from_secs(10)));

        let now = chrono::Utc::now();
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let date_stamp = now.format("%Y%m%d").to_string();
        let target = format!("DynamoDB_20120810.{}", action);
        let host_hdr = if (self.use_tls && self.port == 443) || (!self.use_tls && self.port == 80) {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        };

        let payload_hash = hex_sha256(body.as_bytes());
        let (canonical_headers, signed_headers, token_header_line) = if let Some(tok) = &self.session_token {
            (
                format!(
                    "content-type:application/x-amz-json-1.0\nhost:{}\nx-amz-date:{}\nx-amz-security-token:{}\nx-amz-target:{}\n",
                    host_hdr, amz_date, tok, target
                ),
                "content-type;host;x-amz-date;x-amz-security-token;x-amz-target",
                format!("X-Amz-Security-Token: {}\r\n", tok),
            )
        } else {
            (
                format!(
                    "content-type:application/x-amz-json-1.0\nhost:{}\nx-amz-date:{}\nx-amz-target:{}\n",
                    host_hdr, amz_date, target
                ),
                "content-type;host;x-amz-date;x-amz-target",
                String::new(),
            )
        };
        let canonical_request = format!(
            "POST\n/\n\n{}\n{}\n{}",
            canonical_headers, signed_headers, payload_hash
        );
        let cred_scope = format!("{}/{}/dynamodb/aws4_request", date_stamp, self.region);
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{}\n{}\n{}",
            amz_date,
            cred_scope,
            hex_sha256(canonical_request.as_bytes())
        );

        let k_date = hmac_sha256(format!("AWS4{}", self.secret_key).as_bytes(), date_stamp.as_bytes());
        let k_region = hmac_sha256(&k_date, self.region.as_bytes());
        let k_service = hmac_sha256(&k_region, b"dynamodb");
        let k_signing = hmac_sha256(&k_service, b"aws4_request");
        let signature = to_hex(&hmac_sha256(&k_signing, string_to_sign.as_bytes()));

        let auth_hdr = format!(
            "AWS4-HMAC-SHA256 Credential={}/{}, SignedHeaders={}, Signature={}",
            self.access_key, cred_scope, signed_headers, signature
        );

        let req = format!(
            "POST / HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Type: application/x-amz-json-1.0\r\nX-Amz-Date: {}\r\n{}X-Amz-Target: {}\r\nAuthorization: {}\r\nContent-Length: {}\r\n\r\n{}",
            host_hdr,
            amz_date,
            token_header_line,
            target,
            auth_hdr,
            body.len(),
            body
        );

        let mut raw = Vec::new();
        if self.use_tls {
            let connector = build_tls_connector(&self.profile)?;
            let tls_domain = self.profile.host.trim();
            let mut tls = connector
                .connect(tls_domain, tcp)
                .map_err(|e| format!("DynamoDB TLS handshake failed ({}): {}", tls_domain, e))?;
            tls.write_all(req.as_bytes())
                .map_err(|e| format!("DynamoDB write error: {}", e))?;
            tls.read_to_end(&mut raw)
                .map_err(|e| format!("DynamoDB read error: {}", e))?;
        } else {
            let mut stream = tcp;
            stream
                .write_all(req.as_bytes())
                .map_err(|e| format!("DynamoDB write error: {}", e))?;
            stream
                .read_to_end(&mut raw)
                .map_err(|e| format!("DynamoDB read error: {}", e))?;
        }

        parse_http_json_response(&raw, "DynamoDB")
    }

    pub fn introspect(&self) -> Result<SchemaGraph, String> {
        let list = self.call_api("ListTables", serde_json::json!({}))?;
        let names: Vec<String> = list
            .get("TableNames")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect();

        let mut tables = Vec::new();
        let mut indexes = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);

        for tname in names {
            let desc = if Instant::now() < deadline {
                self.call_api("DescribeTable", serde_json::json!({ "TableName": tname }))
                    .ok()
            } else {
                None
            };
            let tbl_obj = desc.as_ref().and_then(|d| d.get("Table"));
            let item_count = tbl_obj
                .and_then(|t| t.get("ItemCount"))
                .and_then(|v| v.as_i64());
            let size_bytes = tbl_obj
                .and_then(|t| t.get("TableSizeBytes"))
                .and_then(|v| v.as_i64());

            let pk_names: Vec<String> = tbl_obj
                .and_then(|t| t.get("KeySchema"))
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|k| k.get("AttributeName").and_then(|v| v.as_str()).map(String::from))
                        .collect()
                })
                .unwrap_or_default();

            let mut columns = Vec::new();
            if let Some(attrs) = tbl_obj
                .and_then(|t| t.get("AttributeDefinitions"))
                .and_then(|v| v.as_array())
            {
                for a in attrs {
                    let aname = a
                        .get("AttributeName")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let atype = match a.get("AttributeType").and_then(|v| v.as_str()) {
                        Some("N") => "Number",
                        Some("B") => "Binary",
                        _ => "String",
                    };
                    let is_pk = pk_names.contains(&aname);
                    columns.push(ColumnMeta {
                        name: aname,
                        data_type: atype.into(),
                        nullable: !is_pk,
                        is_primary_key: is_pk,
                        is_foreign_key: false,
                        default_value: None,
                    });
                }
            }

            if let Some(gsis) = tbl_obj
                .and_then(|t| t.get("GlobalSecondaryIndexes"))
                .and_then(|v| v.as_array())
            {
                for gsi in gsis {
                    let gname = gsi
                        .get("IndexName")
                        .and_then(|v| v.as_str())
                        .unwrap_or("GSI")
                        .to_string();
                    let gcols: Vec<String> = gsi
                        .get("KeySchema")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|k| k.get("AttributeName").and_then(|v| v.as_str()).map(String::from))
                                .collect()
                        })
                        .unwrap_or_default();
                    indexes.push(IndexMeta {
                        name: gname,
                        table_schema: self.region.clone(),
                        table_name: tname.clone(),
                        columns: gcols,
                        is_primary: false,
                        is_unique: false,
                        method: "GSI".into(),
                        definition: gsi.to_string(),
                    });
                }
            }

            tables.push(TableMeta {
                schema: self.region.clone(),
                name: tname,
                is_view: false,
                row_count_estimate: item_count,
                size_bytes,
                columns,
                ddl: desc.map(|d| serde_json::to_string_pretty(&d).unwrap_or_default()),
            });
        }

        Ok(SchemaGraph {
            database_name: self.region.clone(),
            server_version: format!("Amazon DynamoDB ({})", self.region),
            databases: vec![self.region.clone()],
            schemas: vec![self.region.clone()],
            catalog_schemas: Default::default(),
            tables,
            foreign_keys: Vec::new(),
            indexes,
            triggers: Vec::new(),
        })
    }

    pub fn execute_query(&self, raw_input: &str) -> Result<QueryResult, String> {
        let started = Instant::now();
        let trimmed = raw_input.trim().trim_end_matches(';').trim();

        // Try native PartiQL `ExecuteStatement` first, fallback cleanly to Scan + SQL filter!
        if trimmed.to_uppercase().starts_with("SELECT ") {
            if let Ok(sel) = parse_sql_select(trimmed) {
                let scan = self.call_api(
                    "Scan",
                    serde_json::json!({
                        "TableName": sel.collection,
                        "Limit": sel.limit.unwrap_or(200).max(200)
                    }),
                )?;
                let mut docs: Vec<Value> = scan
                    .get("Items")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .map(unmarshal_dynamo_item)
                    .filter(|d| doc_matches_conditions(d, &sel.filters))
                    .collect();

                if let Some(lim) = sel.limit {
                    docs.truncate(lim);
                }

                return Ok(documents_to_query_result(
                    &docs,
                    &sel.projection,
                    started.elapsed().as_millis() as u64,
                    raw_input.to_string(),
                    Some(self.region.clone()),
                    Some(sel.collection),
                    Some("SQL -> DynamoDB Scan".into()),
                ));
            }
        }

        // Direct PartiQL ExecuteStatement
        let res = self.call_api(
            "ExecuteStatement",
            serde_json::json!({ "Statement": trimmed }),
        )?;
        let docs: Vec<Value> = res
            .get("Items")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(unmarshal_dynamo_item)
            .collect();
        Ok(documents_to_query_result(
            &docs,
            &[],
            started.elapsed().as_millis() as u64,
            raw_input.to_string(),
            Some(self.region.clone()),
            None,
            Some("DynamoDB PartiQL".into()),
        ))
    }
}

pub fn unmarshal_dynamo_item(item: &Value) -> Value {
    let Some(map) = item.as_object() else {
        return item.clone();
    };
    let mut out = Map::new();
    for (k, v) in map {
        out.insert(k.clone(), unmarshal_attr(v));
    }
    Value::Object(out)
}

fn unmarshal_attr(v: &Value) -> Value {
    let Some(obj) = v.as_object() else {
        return v.clone();
    };
    if let Some(s) = obj.get("S") {
        s.clone()
    } else if let Some(n) = obj.get("N").and_then(|x| x.as_str()) {
        if let Ok(i) = n.parse::<i64>() {
            Value::Number(i.into())
        } else if let Ok(f) = n.parse::<f64>() {
            serde_json::Number::from_f64(f)
                .map(Value::Number)
                .unwrap_or_else(|| Value::String(n.to_string()))
        } else {
            Value::String(n.to_string())
        }
    } else if let Some(b) = obj.get("BOOL") {
        b.clone()
    } else if obj.contains_key("NULL") {
        Value::Null
    } else if let Some(m) = obj.get("M") {
        unmarshal_dynamo_item(m)
    } else if let Some(l) = obj.get("L").and_then(|x| x.as_array()) {
        Value::Array(l.iter().map(unmarshal_attr).collect())
    } else if let Some(ss) = obj.get("SS") {
        ss.clone()
    } else if let Some(ns) = obj.get("NS") {
        ns.clone()
    } else {
        v.clone()
    }
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = <HmacSha256 as KeyInit>::new_from_slice(key).expect("hmac");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn hex_sha256(data: &[u8]) -> String {
    to_hex(&Sha256::digest(data))
}

fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{:02x}", b));
    }
    out
}
