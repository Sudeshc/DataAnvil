// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

use crate::models::{DbUserInfo, EngineKind, QueryResult, UserManageOp, UserPrivilegePreset};

/// Returns the introspection SQL to list database users/roles for supported engines.
pub fn list_users_sql(engine: EngineKind) -> Result<&'static str, String> {
    if engine.is_postgres_wire() {
        Ok("SELECT rolname, rolsuper, rolcanlogin, rolcreatedb, rolcreaterole, COALESCE(rolvaliduntil::text, '') AS valid_until FROM pg_roles WHERE rolname NOT LIKE 'pg_%' ORDER BY rolname;")
    } else if engine.is_mysql_wire() {
        Ok("SELECT User, Host, Super_priv, account_locked, plugin FROM mysql.user ORDER BY User, Host;")
    } else if engine.is_tds_wire() {
        Ok("SELECT name, type_desc, is_disabled, COALESCE(default_database_name, '') FROM sys.server_principals WHERE type IN ('S','U','G') AND name NOT LIKE '##%' ORDER BY name;")
    } else if engine == EngineKind::Oracle {
        Ok("SELECT username, common, created FROM all_users ORDER BY username")
    } else {
        Err(format!(
            "User management is supported for PostgreSQL, MySQL/MariaDB, SQL Server, Oracle, and MongoDB (not {}).",
            engine.label()
        ))
    }
}

/// Parses a `QueryResult` returned by `list_users_sql` into structured `DbUserInfo` rows.
pub fn parse_users_result(engine: EngineKind, res: &QueryResult) -> Vec<DbUserInfo> {
    let mut out = Vec::new();
    for r in &res.rows {
        if engine.is_postgres_wire() && r.len() >= 6 {
            let is_super = r[1].display_text().eq_ignore_ascii_case("true") || r[1].display_text() == "t";
            let can_login = r[2].display_text().eq_ignore_ascii_case("true") || r[2].display_text() == "t";
            let create_db = r[3].display_text().eq_ignore_ascii_case("true") || r[3].display_text() == "t";
            let create_role = r[4].display_text().eq_ignore_ascii_case("true") || r[4].display_text() == "t";
            let mut caps = Vec::new();
            if is_super {
                caps.push("SUPERUSER");
            }
            if create_db {
                caps.push("CREATEDB");
            }
            if create_role {
                caps.push("CREATEROLE");
            }
            if can_login {
                caps.push("LOGIN");
            }
            out.push(DbUserInfo {
                username: r[0].display_text(),
                host: "%".into(),
                is_superuser: is_super,
                can_login,
                locked: !can_login,
                roles: caps.join(", "),
                auth_plugin: "SCRAM / Role".into(),
            });
        } else if engine.is_mysql_wire() && r.len() >= 5 {
            let is_super = r[2].display_text().eq_ignore_ascii_case("Y");
            let locked = r[3].display_text().eq_ignore_ascii_case("Y");
            out.push(DbUserInfo {
                username: r[0].display_text(),
                host: r[1].display_text(),
                is_superuser: is_super,
                can_login: !locked,
                locked,
                roles: if is_super { "SUPER".into() } else { "USER".into() },
                auth_plugin: r[4].display_text(),
            });
        } else if engine.is_tds_wire() && r.len() >= 4 {
            let disabled = r[2].display_text() == "1" || r[2].display_text().eq_ignore_ascii_case("true");
            let uname = r[0].display_text();
            out.push(DbUserInfo {
                username: uname.clone(),
                host: r[3].display_text(),
                is_superuser: uname.eq_ignore_ascii_case("sa"),
                can_login: !disabled,
                locked: disabled,
                roles: r[1].display_text(),
                auth_plugin: r[1].display_text(),
            });
        } else if engine == EngineKind::Oracle && !r.is_empty() {
            let uname = r[0].display_text();
            let is_super = matches!(uname.as_str(), "SYS" | "SYSTEM");
            out.push(DbUserInfo {
                username: uname,
                host: "%".into(),
                is_superuser: is_super,
                can_login: true,
                locked: false,
                roles: if is_super { "DBA / SYSTEM".into() } else { "SCHEMA USER".into() },
                auth_plugin: "ORACLE".into(),
            });
        }
    }
    out
}

/// Generates engine-accurate SQL statements for creating/updating/granting/dropping DB users.
pub fn build_user_manage_sql(
    engine: EngineKind,
    database: &str,
    op: &UserManageOp,
) -> Result<Vec<String>, String> {
    let esc_lit = |s: &str| s.replace('\'', "''");
    let db = if database.is_empty() { "postgres" } else { database };

    if engine.is_postgres_wire() {
        match op {
            UserManageOp::CreateUser {
                username,
                password,
                preset,
                ..
            } => {
                let u = engine.quote_ident(username);
                let super_kw = if *preset == UserPrivilegePreset::Superuser {
                    " SUPERUSER CREATEDB CREATEROLE"
                } else if *preset == UserPrivilegePreset::DbAdmin {
                    " CREATEDB"
                } else {
                    ""
                };
                let mut stmts = vec![format!(
                    "CREATE ROLE {} LOGIN{} PASSWORD '{}';",
                    u,
                    super_kw,
                    esc_lit(password)
                )];
                stmts.extend(pg_grant_stmts(engine, db, &u, *preset));
                Ok(stmts)
            }
            UserManageOp::ChangePassword {
                username,
                new_password,
                ..
            } => Ok(vec![format!(
                "ALTER ROLE {} WITH PASSWORD '{}';",
                engine.quote_ident(username),
                esc_lit(new_password)
            )]),
            UserManageOp::GrantPreset {
                username, preset, ..
            } => Ok(pg_grant_stmts(
                engine,
                db,
                &engine.quote_ident(username),
                *preset,
            )),
            UserManageOp::RevokeAll { username, .. } => {
                let u = engine.quote_ident(username);
                Ok(vec![
                    format!("REVOKE ALL PRIVILEGES ON ALL TABLES IN SCHEMA public FROM {};", u),
                    format!("REVOKE ALL PRIVILEGES ON SCHEMA public FROM {};", u),
                    format!("REVOKE ALL PRIVILEGES ON DATABASE {} FROM {};", engine.quote_ident(db), u),
                ])
            }
            UserManageOp::DropUser { username, .. } => {
                let u = engine.quote_ident(username);
                Ok(vec![
                    format!("REVOKE ALL PRIVILEGES ON ALL TABLES IN SCHEMA public FROM {};", u),
                    format!("REVOKE ALL PRIVILEGES ON SCHEMA public FROM {};", u),
                    format!("REVOKE ALL PRIVILEGES ON DATABASE {} FROM {};", engine.quote_ident(db), u),
                    format!("DROP ROLE IF EXISTS {};", u),
                ])
            }
        }
    } else if engine.is_mysql_wire() {
        let user_spec = |u: &str, h: &str| {
            let host = if h.trim().is_empty() { "%" } else { h.trim() };
            format!("'{}'@'{}'", esc_lit(u), esc_lit(host))
        };
        match op {
            UserManageOp::CreateUser {
                username,
                host,
                password,
                preset,
            } => {
                let us = user_spec(username, host);
                let mut stmts = vec![format!(
                    "CREATE USER IF NOT EXISTS {} IDENTIFIED BY '{}';",
                    us,
                    esc_lit(password)
                )];
                stmts.extend(mysql_grant_stmts(engine, db, &us, *preset));
                stmts.push("FLUSH PRIVILEGES;".into());
                Ok(stmts)
            }
            UserManageOp::ChangePassword {
                username,
                host,
                new_password,
            } => Ok(vec![
                format!(
                    "ALTER USER {} IDENTIFIED BY '{}';",
                    user_spec(username, host),
                    esc_lit(new_password)
                ),
                "FLUSH PRIVILEGES;".into(),
            ]),
            UserManageOp::GrantPreset {
                username,
                host,
                preset,
            } => {
                let mut stmts = mysql_grant_stmts(engine, db, &user_spec(username, host), *preset);
                stmts.push("FLUSH PRIVILEGES;".into());
                Ok(stmts)
            }
            UserManageOp::RevokeAll { username, host } => Ok(vec![
                format!(
                    "REVOKE ALL PRIVILEGES ON {}.* FROM {};",
                    engine.quote_ident(db),
                    user_spec(username, host)
                ),
                "FLUSH PRIVILEGES;".into(),
            ]),
            UserManageOp::DropUser { username, host } => Ok(vec![
                format!("DROP USER IF EXISTS {};", user_spec(username, host)),
                "FLUSH PRIVILEGES;".into(),
            ]),
        }
    } else if engine.is_tds_wire() {
        match op {
            UserManageOp::CreateUser {
                username,
                password,
                preset,
                ..
            } => {
                let u = engine.quote_ident(username);
                let mut stmts = vec![
                    format!(
                        "CREATE LOGIN {} WITH PASSWORD = '{}', CHECK_POLICY = OFF;",
                        u,
                        esc_lit(password)
                    ),
                    format!("CREATE USER {} FOR LOGIN {};", u, u),
                ];
                stmts.extend(mssql_grant_stmts(&u, *preset));
                Ok(stmts)
            }
            UserManageOp::ChangePassword {
                username,
                new_password,
                ..
            } => Ok(vec![format!(
                "ALTER LOGIN {} WITH PASSWORD = '{}';",
                engine.quote_ident(username),
                esc_lit(new_password)
            )]),
            UserManageOp::GrantPreset {
                username, preset, ..
            } => Ok(mssql_grant_stmts(&engine.quote_ident(username), *preset)),
            UserManageOp::RevokeAll { username, .. } => {
                let u = engine.quote_ident(username);
                Ok(vec![
                    format!("ALTER ROLE [db_datareader] DROP MEMBER {};", u),
                    format!("ALTER ROLE [db_datawriter] DROP MEMBER {};", u),
                ])
            }
            UserManageOp::DropUser { username, .. } => {
                let u = engine.quote_ident(username);
                Ok(vec![
                    format!("IF EXISTS (SELECT 1 FROM sys.database_principals WHERE name = '{}') DROP USER {};", esc_lit(username), u),
                    format!("IF EXISTS (SELECT 1 FROM sys.server_principals WHERE name = '{}') DROP LOGIN {};", esc_lit(username), u),
                ])
            }
        }
    } else if engine == EngineKind::Oracle {
        let u = engine.quote_ident(username_of(op));
        match op {
            UserManageOp::CreateUser {
                password, preset, ..
            } => {
                let mut stmts = vec![format!(
                    "CREATE USER {} IDENTIFIED BY \"{}\"",
                    u,
                    password.replace('"', "\"\"")
                )];
                stmts.extend(oracle_grant_stmts(&u, *preset));
                Ok(stmts)
            }
            UserManageOp::ChangePassword { new_password, .. } => Ok(vec![format!(
                "ALTER USER {} IDENTIFIED BY \"{}\"",
                u,
                new_password.replace('"', "\"\"")
            )]),
            UserManageOp::GrantPreset { preset, .. } => Ok(oracle_grant_stmts(&u, *preset)),
            UserManageOp::RevokeAll { .. } => Ok(vec![format!("REVOKE RESOURCE FROM {}", u)]),
            UserManageOp::DropUser { .. } => Ok(vec![format!("DROP USER {} CASCADE", u)]),
        }
    } else {
        Err(format!(
            "SQL user management is not supported on {}.",
            engine.label()
        ))
    }
}

fn username_of(op: &UserManageOp) -> &str {
    match op {
        UserManageOp::CreateUser { username, .. }
        | UserManageOp::ChangePassword { username, .. }
        | UserManageOp::GrantPreset { username, .. }
        | UserManageOp::RevokeAll { username, .. }
        | UserManageOp::DropUser { username, .. } => username,
    }
}

fn oracle_grant_stmts(u: &str, preset: UserPrivilegePreset) -> Vec<String> {
    match preset {
        UserPrivilegePreset::ReadOnly => vec![format!("GRANT CREATE SESSION TO {}", u)],
        UserPrivilegePreset::ReadWrite => vec![
            format!("GRANT CREATE SESSION, CREATE TABLE, CREATE VIEW, CREATE SEQUENCE TO {}", u),
            format!("ALTER USER {} QUOTA UNLIMITED ON USERS", u),
        ],
        UserPrivilegePreset::DbAdmin => vec![
            format!("GRANT CONNECT, RESOURCE, CREATE VIEW, CREATE PROCEDURE TO {}", u),
            format!("ALTER USER {} QUOTA UNLIMITED ON USERS", u),
        ],
        UserPrivilegePreset::Superuser => vec![format!("GRANT DBA TO {}", u)],
    }
}

fn pg_grant_stmts(
    engine: EngineKind,
    db: &str,
    u: &str,
    preset: UserPrivilegePreset,
) -> Vec<String> {
    let db_q = engine.quote_ident(db);
    match preset {
        UserPrivilegePreset::ReadOnly => vec![
            format!("GRANT CONNECT ON DATABASE {} TO {};", db_q, u),
            format!("GRANT USAGE ON SCHEMA public TO {};", u),
            format!("GRANT SELECT ON ALL TABLES IN SCHEMA public TO {};", u),
        ],
        UserPrivilegePreset::ReadWrite => vec![
            format!("GRANT CONNECT ON DATABASE {} TO {};", db_q, u),
            format!("GRANT USAGE ON SCHEMA public TO {};", u),
            format!(
                "GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO {};",
                u
            ),
        ],
        UserPrivilegePreset::DbAdmin => vec![
            format!("GRANT ALL PRIVILEGES ON DATABASE {} TO {};", db_q, u),
            format!("GRANT ALL PRIVILEGES ON SCHEMA public TO {};", u),
            format!("GRANT ALL PRIVILEGES ON ALL TABLES IN SCHEMA public TO {};", u),
        ],
        UserPrivilegePreset::Superuser => vec![format!("ALTER ROLE {} WITH SUPERUSER;", u)],
    }
}

fn mysql_grant_stmts(
    engine: EngineKind,
    db: &str,
    us: &str,
    preset: UserPrivilegePreset,
) -> Vec<String> {
    let db_q = engine.quote_ident(db);
    match preset {
        UserPrivilegePreset::ReadOnly => vec![format!("GRANT SELECT ON {}.* TO {};", db_q, us)],
        UserPrivilegePreset::ReadWrite => vec![format!(
            "GRANT SELECT, INSERT, UPDATE, DELETE ON {}.* TO {};",
            db_q, us
        )],
        UserPrivilegePreset::DbAdmin => {
            vec![format!("GRANT ALL PRIVILEGES ON {}.* TO {};", db_q, us)]
        }
        UserPrivilegePreset::Superuser => {
            vec![format!("GRANT ALL PRIVILEGES ON *.* TO {} WITH GRANT OPTION;", us)]
        }
    }
}

fn mssql_grant_stmts(u: &str, preset: UserPrivilegePreset) -> Vec<String> {
    match preset {
        UserPrivilegePreset::ReadOnly => vec![format!("ALTER ROLE [db_datareader] ADD MEMBER {};", u)],
        UserPrivilegePreset::ReadWrite => vec![
            format!("ALTER ROLE [db_datareader] ADD MEMBER {};", u),
            format!("ALTER ROLE [db_datawriter] ADD MEMBER {};", u),
        ],
        UserPrivilegePreset::DbAdmin => vec![format!("ALTER ROLE [db_owner] ADD MEMBER {};", u)],
        UserPrivilegePreset::Superuser => vec![format!("ALTER SERVER ROLE [sysadmin] ADD MEMBER {};", u)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_user_management_sql_for_pg_mysql_and_mssql() {
        let op = UserManageOp::CreateUser {
            username: "analyst_ro".into(),
            host: "%".into(),
            password: "StrongPass123!".into(),
            preset: UserPrivilegePreset::ReadOnly,
        };
        let pg = build_user_manage_sql(EngineKind::Postgres, "dataanvil_demo", &op).expect("pg");
        assert!(pg[0].contains("CREATE ROLE \"analyst_ro\" LOGIN PASSWORD"));
        assert!(pg.iter().any(|s| s.contains("GRANT SELECT ON ALL TABLES")));

        let my = build_user_manage_sql(EngineKind::MySql, "dataanvil_demo", &op).expect("mysql");
        assert!(my[0].contains("CREATE USER IF NOT EXISTS 'analyst_ro'@'%'"));

        let ms = build_user_manage_sql(EngineKind::MsSql, "dataanvil_demo", &op).expect("mssql");
        assert!(ms[0].contains("CREATE LOGIN [analyst_ro]"));
        assert!(ms.iter().any(|s| s.contains("db_datareader")));
    }
}
