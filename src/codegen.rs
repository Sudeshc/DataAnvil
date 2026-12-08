// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

//! NoSQLBooster / Studio 3T Query-to-Code Generator.
//!
//! Translates active MongoDB / DocumentDB (`find`, `aggregate`, or shell calls) AND
//! relational SQL queries into ready-to-paste driver code across 6 languages:
//! Python, Node.js / TypeScript, Rust, Go, Java, and C#.

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CodeTargetLang {
    #[default]
    Python,
    NodeJs,
    Rust,
    Go,
    Java,
    CSharp,
}

impl CodeTargetLang {
    pub fn all() -> [Self; 6] {
        [
            Self::Python,
            Self::NodeJs,
            Self::Rust,
            Self::Go,
            Self::Java,
            Self::CSharp,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Python => "Python",
            Self::NodeJs => "Node.js",
            Self::Rust => "Rust",
            Self::Go => "Go",
            Self::Java => "Java",
            Self::CSharp => "C#",
        }
    }
}

/// Generates idiomatic driver source code from an active query string (MongoDB JSON command,
/// `db.coll.find(...)`, or SQL statement).
pub fn generate_driver_code(
    lang: CodeTargetLang,
    is_mongo_engine: bool,
    default_db: &str,
    default_table: &str,
    raw_query: &str,
) -> String {
    let trimmed = raw_query.trim();
    if is_mongo_engine && trimmed.starts_with('{') {
        if let Ok(cmd) = serde_json::from_str::<Value>(trimmed) {
            return generate_mongo_cmd_code(lang, default_db, default_table, &cmd);
        }
    }
    if is_mongo_engine {
        if let Some((coll, method, args)) = crate::db::mongo::parse_mongo_shell_call(trimmed) {
            let db_name = if default_db.is_empty() {
                "mydb"
            } else {
                default_db
            };
            if method == "aggregate" {
                let pipe: Value =
                    serde_json::from_str(args.trim()).unwrap_or_else(|_| serde_json::json!([]));
                let cmd = serde_json::json!({
                    "$db": db_name,
                    "aggregate": coll,
                    "pipeline": pipe
                });
                return generate_mongo_cmd_code(lang, db_name, &coll, &cmd);
            } else {
                let filt: Value =
                    serde_json::from_str(args.trim()).unwrap_or_else(|_| serde_json::json!({}));
                let cmd = serde_json::json!({
                    "$db": db_name,
                    "find": coll,
                    "filter": filt,
                    "limit": 200
                });
                return generate_mongo_cmd_code(lang, db_name, &coll, &cmd);
            }
        }
    }
    generate_sql_driver_code(lang, default_db, trimmed)
}

fn generate_mongo_cmd_code(
    lang: CodeTargetLang,
    default_db: &str,
    default_coll: &str,
    cmd: &Value,
) -> String {
    let db_name = cmd
        .get("$db")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(if default_db.is_empty() {
            "mydb"
        } else {
            default_db
        });

    if let Some(agg_coll) = cmd.get("aggregate").and_then(|v| v.as_str()) {
        let pipeline = cmd
            .get("pipeline")
            .cloned()
            .unwrap_or_else(|| serde_json::json!([]));
        let pretty_pipe =
            serde_json::to_string_pretty(&pipeline).unwrap_or_else(|_| "[]".to_string());
        return match lang {
            CodeTargetLang::Python => format!(
                "# pip install pymongo\nfrom pymongo import MongoClient\n\nclient = MongoClient(\"mongodb://localhost:27017\")\ndb = client[\"{db_name}\"]\npipeline = {pretty_pipe}\n\nfor doc in db[\"{agg_coll}\"].aggregate(pipeline):\n    print(doc)\n"
            ),
            CodeTargetLang::NodeJs => format!(
                "// npm install mongodb\nimport {{ MongoClient }} from \"mongodb\";\n\nconst client = new MongoClient(process.env.MONGO_URI ?? \"mongodb://localhost:27017\");\nawait client.connect();\nconst db = client.db(\"{db_name}\");\nconst pipeline = {pretty_pipe};\n\nconst results = await db.collection(\"{agg_coll}\").aggregate(pipeline).toArray();\nconsole.log(results);\nawait client.close();\n"
            ),
            CodeTargetLang::Rust => format!(
                "// Cargo.toml: mongodb = \"3\", futures = \"0.3\", serde_json = \"1\"\nuse futures::TryStreamExt;\nuse mongodb::{{bson::Document, Client}};\n\n#[tokio::main]\nasync fn main() -> mongodb::error::Result<()> {{\n    let client = Client::with_uri_str(\"mongodb://localhost:27017\").await?;\n    let coll = client.database(\"{db_name}\").collection::<Document>(\"{agg_coll}\");\n    let pipeline_json = r#\"{pretty_pipe}\"#;\n    let stages: Vec<Document> = serde_json::from_str(pipeline_json).expect(\"valid pipeline\");\n    let mut cursor = coll.aggregate(stages).await?;\n    while let Some(doc) = cursor.try_next().await? {{\n        println!(\"{{:?}}\", doc);\n    }}\n    Ok(())\n}}\n"
            ),
            CodeTargetLang::Go => format!(
                "package main\n\nimport (\n\t\"context\"\n\t\"fmt\"\n\t\"go.mongodb.org/mongo-driver/bson\"\n\t\"go.mongodb.org/mongo-driver/mongo\"\n\t\"go.mongodb.org/mongo-driver/mongo/options\"\n)\n\nfunc main() {{\n\tctx := context.Background()\n\tclient, _ := mongo.Connect(ctx, options.Client().ApplyURI(\"mongodb://localhost:27017\"))\n\tdefer client.Disconnect(ctx)\n\n\tvar pipeline mongo.Pipeline\n\t_ = bson.UnmarshalExtJSON([]byte(`{pretty_pipe}`), true, &pipeline)\n\tcur, _ := client.Database(\"{db_name}\").Collection(\"{agg_coll}\").Aggregate(ctx, pipeline)\n\tvar results []bson.M\n\t_ = cur.All(ctx, &results)\n\tfmt.Println(results)\n}}\n"
            ),
            CodeTargetLang::Java => format!(
                "import com.mongodb.client.*;\nimport org.bson.BsonArray;\nimport org.bson.Document;\nimport java.util.stream.Collectors;\n\npublic class MongoAggQuery {{\n    public static void main(String[] args) {{\n        try (MongoClient client = MongoClients.create(\"mongodb://localhost:27017\")) {{\n            MongoCollection<Document> coll = client.getDatabase(\"{db_name}\").getCollection(\"{agg_coll}\");\n            var pipeline = BsonArray.parse(\"\"\"\n{pretty_pipe}\n\"\"\").stream().map(v -> Document.parse(v.asDocument().toJson())).collect(Collectors.toList());\n            coll.aggregate(pipeline).forEach(doc -> System.out.println(doc.toJson()));\n        }}\n    }}\n}}\n"
            ),
            CodeTargetLang::CSharp => format!(
                "using MongoDB.Bson;\nusing MongoDB.Bson.Serialization;\nusing MongoDB.Driver;\n\nvar client = new MongoClient(\"mongodb://localhost:27017\");\nvar coll = client.GetDatabase(\"{db_name}\").GetCollection<BsonDocument>(\"{agg_coll}\");\nvar stages = BsonSerializer.Deserialize<BsonArray>(@\"{escaped}\");\nvar pipeline = stages.Select(s => s.AsBsonDocument).ToList();\nvar docs = await coll.Aggregate<BsonDocument>(pipeline).ToListAsync();\nforeach (var doc in docs) Console.WriteLine(doc.ToJson());\n",
                escaped = pretty_pipe.replace('"', "\"\"")
            ),
        };
    }

    let coll = cmd
        .get("find")
        .and_then(|v| v.as_str())
        .unwrap_or(if default_coll.is_empty() {
            "collection"
        } else {
            default_coll
        });
    let filter = cmd
        .get("filter")
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    let proj = cmd.get("projection");
    let sort = cmd.get("sort");
    let limit = cmd.get("limit").and_then(|v| v.as_i64()).unwrap_or(200);

    let filter_s = serde_json::to_string_pretty(&filter).unwrap_or_else(|_| "{}".into());
    let proj_s = proj
        .and_then(|v| serde_json::to_string(v).ok())
        .unwrap_or_default();
    let sort_s = sort
        .and_then(|v| serde_json::to_string(v).ok())
        .unwrap_or_default();

    match lang {
        CodeTargetLang::Python => {
            let mut chain = format!("cursor = db[\"{coll}\"].find({filter_s}");
            if !proj_s.is_empty() {
                chain.push_str(&format!(", {proj_s}"));
            }
            chain.push(')');
            if !sort_s.is_empty() {
                chain.push_str(&format!(".sort(list(({sort_s}).items()))"));
            }
            chain.push_str(&format!(".limit({limit})"));
            format!(
                "# pip install pymongo\nfrom pymongo import MongoClient\n\nclient = MongoClient(\"mongodb://localhost:27017\")\ndb = client[\"{db_name}\"]\n\n{chain}\nfor doc in cursor:\n    print(doc)\n"
            )
        }
        CodeTargetLang::NodeJs => {
            let mut chain = format!("db.collection(\"{coll}\").find({filter_s})");
            if !proj_s.is_empty() {
                chain.push_str(&format!("\n  .project({proj_s})"));
            }
            if !sort_s.is_empty() {
                chain.push_str(&format!("\n  .sort({sort_s})"));
            }
            chain.push_str(&format!("\n  .limit({limit})\n  .toArray()"));
            format!(
                "// npm install mongodb\nimport {{ MongoClient }} from \"mongodb\";\n\nconst client = new MongoClient(process.env.MONGO_URI ?? \"mongodb://localhost:27017\");\nawait client.connect();\nconst db = client.db(\"{db_name}\");\n\nconst docs = await {chain};\nconsole.log(docs);\nawait client.close();\n"
            )
        }
        CodeTargetLang::Rust => format!(
            "// Cargo.toml: mongodb = \"3\", futures = \"0.3\", serde_json = \"1\"\nuse futures::TryStreamExt;\nuse mongodb::{{bson::Document, Client}};\n\n#[tokio::main]\nasync fn main() -> mongodb::error::Result<()> {{\n    let client = Client::with_uri_str(\"mongodb://localhost:27017\").await?;\n    let coll = client.database(\"{db_name}\").collection::<Document>(\"{coll}\");\n    let filter: Document = serde_json::from_str(r#\"{filter_s}\"#).expect(\"valid filter\");\n    let mut cursor = coll.find(filter).limit({limit}).await?;\n    while let Some(doc) = cursor.try_next().await? {{\n        println!(\"{{:?}}\", doc);\n    }}\n    Ok(())\n}}\n"
        ),
        CodeTargetLang::Go => format!(
            "package main\n\nimport (\n\t\"context\"\n\t\"fmt\"\n\t\"go.mongodb.org/mongo-driver/bson\"\n\t\"go.mongodb.org/mongo-driver/mongo\"\n\t\"go.mongodb.org/mongo-driver/mongo/options\"\n)\n\nfunc main() {{\n\tctx := context.Background()\n\tclient, _ := mongo.Connect(ctx, options.Client().ApplyURI(\"mongodb://localhost:27017\"))\n\tdefer client.Disconnect(ctx)\n\n\tvar filter bson.M\n\t_ = bson.UnmarshalExtJSON([]byte(`{filter_s}`), true, &filter)\n\topts := options.Find().SetLimit({limit})\n\tcur, _ := client.Database(\"{db_name}\").Collection(\"{coll}\").Find(ctx, filter, opts)\n\tvar docs []bson.M\n\t_ = cur.All(ctx, &docs)\n\tfmt.Println(docs)\n}}\n"
        ),
        CodeTargetLang::Java => format!(
            "import com.mongodb.client.*;\nimport org.bson.Document;\n\npublic class MongoFindQuery {{\n    public static void main(String[] args) {{\n        try (MongoClient client = MongoClients.create(\"mongodb://localhost:27017\")) {{\n            MongoCollection<Document> coll = client.getDatabase(\"{db_name}\").getCollection(\"{coll}\");\n            Document filter = Document.parse(\"\"\"\n{filter_s}\n\"\"\");\n            coll.find(filter).limit({limit}).forEach(doc -> System.out.println(doc.toJson()));\n        }}\n    }}\n}}\n"
        ),
        CodeTargetLang::CSharp => format!(
            "using MongoDB.Bson;\nusing MongoDB.Driver;\n\nvar client = new MongoClient(\"mongodb://localhost:27017\");\nvar coll = client.GetDatabase(\"{db_name}\").GetCollection<BsonDocument>(\"{coll}\");\nvar filter = BsonDocument.Parse(@\"{escaped}\");\nvar docs = await coll.Find(filter).Limit({limit}).ToListAsync();\nforeach (var doc in docs) Console.WriteLine(doc.ToJson());\n",
            escaped = filter_s.replace('"', "\"\"")
        ),
    }
}

fn generate_sql_driver_code(lang: CodeTargetLang, default_db: &str, sql: &str) -> String {
    let db_hint = if default_db.is_empty() {
        "mydb"
    } else {
        default_db
    };
    let clean_sql = sql.trim();
    match lang {
        CodeTargetLang::Python => format!(
            "# pip install psycopg[binary]\nimport psycopg\n\nsql = \"\"\"\n{clean_sql}\n\"\"\"\n\nwith psycopg.connect(\"postgresql://user:password@localhost:5432/{db_hint}\") as conn:\n    with conn.cursor() as cur:\n        cur.execute(sql)\n        for row in cur.fetchall():\n            print(row)\n"
        ),
        CodeTargetLang::NodeJs => format!(
            "// npm install pg\nimport pg from \"pg\";\n\nconst pool = new pg.Pool({{ connectionString: process.env.DATABASE_URL ?? \"postgresql://localhost:5432/{db_hint}\" }});\nconst sql = `\n{escaped}\n`;\n\nconst {{ rows }} = await pool.query(sql);\nconsole.table(rows);\nawait pool.end();\n",
            escaped = clean_sql.replace('`', "\\`")
        ),
        CodeTargetLang::Rust => format!(
            "// Cargo.toml: sqlx = {{ version = \"0.8\", features = [\"runtime-tokio\", \"postgres\"] }}\nuse sqlx::{{postgres::PgPoolOptions, Row}};\n\n#[tokio::main]\nasync fn main() -> Result<(), sqlx::Error> {{\n    let pool = PgPoolOptions::new()\n        .max_connections(5)\n        .connect(\"postgres://user:password@localhost:5432/{db_hint}\")\n        .await?;\n    let rows = sqlx::query(r#\"\n{clean_sql}\n\"#)\n        .fetch_all(&pool)\n        .await?;\n    println!(\"Fetched {{}} row(s)\", rows.len());\n    Ok(())\n}}\n"
        ),
        CodeTargetLang::Go => format!(
            "package main\n\nimport (\n\t\"context\"\n\t\"database/sql\"\n\t\"fmt\"\n\t_ \"github.com/lib/pq\"\n)\n\nfunc main() {{\n\tdb, _ := sql.Open(\"postgres\", \"postgres://user:password@localhost:5432/{db_hint}?sslmode=disable\")\n\tdefer db.Close()\n\n\trows, _ := db.QueryContext(context.Background(), `\n{clean_sql}\n`)\n\tdefer rows.Close()\n\tfmt.Println(\"Query executed successfully\")\n}}\n"
        ),
        CodeTargetLang::Java => format!(
            "import java.sql.*;\n\npublic class SqlQueryRunner {{\n    public static void main(String[] args) throws Exception {{\n        String sql = \"\"\"\n{clean_sql}\n\"\"\";\n        try (Connection conn = DriverManager.getConnection(\"jdbc:postgresql://localhost:5432/{db_hint}\", \"user\", \"password\");\n             PreparedStatement ps = conn.prepareStatement(sql);\n             ResultSet rs = ps.executeQuery()) {{\n            int cols = rs.getMetaData().getColumnCount();\n            while (rs.next()) {{\n                for (int i = 1; i <= cols; i++) System.out.print(rs.getString(i) + \"\\t\");\n                System.out.println();\n            }}\n        }}\n    }}\n}}\n"
        ),
        CodeTargetLang::CSharp => format!(
            "using Npgsql;\n\nawait using var conn = new NpgsqlConnection(\"Host=localhost;Database={db_hint};Username=user;Password=password\");\nawait conn.OpenAsync();\nawait using var cmd = new NpgsqlCommand(@\"{escaped}\", conn);\nawait using var reader = await cmd.ExecuteReaderAsync();\nwhile (await reader.ReadAsync())\n{{\n    Console.WriteLine(reader.GetValue(0));\n}}\n",
            escaped = clean_sql.replace('"', "\"\"")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_mongo_and_sql_code_in_all_six_languages() {
        let mongo_find = r#"{"$db":"audit_db","find":"audit_logs","filter":{"severity":"WARN"},"sort":{"timestamp":-1},"limit":50}"#;
        let mongo_agg = r#"{"$db":"analytics_db","aggregate":"events","pipeline":[{"$match":{"engine":"DocumentDB"}},{"$count":"total"}]}"#;
        let sql = "SELECT id, status, total_amount FROM public.orders WHERE status = 'delivered' LIMIT 100;";

        for lang in CodeTargetLang::all() {
            let c1 = generate_driver_code(lang, true, "audit_db", "audit_logs", mongo_find);
            assert!(c1.contains("audit_logs"), "{:?} find missing collection", lang);
            assert!(c1.contains("WARN"), "{:?} find missing filter", lang);

            let c2 = generate_driver_code(lang, true, "analytics_db", "events", mongo_agg);
            assert!(c2.contains("events"), "{:?} agg missing collection", lang);
            assert!(c2.contains("$match"), "{:?} agg missing stage", lang);

            let c3 = generate_driver_code(lang, false, "commerce_prod", "orders", sql);
            assert!(c3.contains("SELECT id, status"), "{:?} sql missing query", lang);
        }
    }
}
