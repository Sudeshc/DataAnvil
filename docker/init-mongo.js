// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT
//
// Seeded MongoDB 7 demo collections for DataForge (rich nested JSON documents + indexes).

db = db.getSiblingDB("dataforge_demo");

db.customers.insertMany([
  {
    customer_code: "CUST-1001",
    full_name: "Maya Lin",
    email: "maya.lin@acme.io",
    tier: "Enterprise",
    active: true,
    address: { city: "Seattle", state: "WA", country: "USA" },
    tags: ["vip", "early-adopter", "cloud"],
    ltv_usd: 14850.50
  },
  {
    customer_code: "CUST-1002",
    full_name: "Liam Patel",
    email: "liam.patel@globex.dev",
    tier: "Pro",
    active: true,
    address: { city: "Austin", state: "TX", country: "USA" },
    tags: ["developer", "analytics"],
    ltv_usd: 6420.00
  },
  {
    customer_code: "CUST-1003",
    full_name: "Sofia Alvarez",
    email: "sofia@northstar.co",
    tier: "Enterprise",
    active: true,
    address: { city: "Toronto", state: "ON", country: "Canada" },
    tags: ["vip", "multi-region"],
    ltv_usd: 22910.75
  }
]);
db.customers.createIndex({ email: 1 }, { unique: true, name: "idx_customers_email_uniq" });
db.customers.createIndex({ tier: 1, ltv_usd: -1 }, { name: "idx_customers_tier_ltv" });

db.orders.insertMany([
  {
    order_no: "ORD-9001",
    customer_email: "maya.lin@acme.io",
    status: "delivered",
    total_usd: 1299.00,
    items: [
      { sku: "DF-PRO-1Y", name: "DataForge Pro Seat", qty: 3, price: 299.00 },
      { sku: "DF-SUP-24", name: "Priority Support", qty: 1, price: 402.00 }
    ],
    shipping: { carrier: "FedEx", priority: "Express" }
  },
  {
    order_no: "ORD-9002",
    customer_email: "liam.patel@globex.dev",
    status: "processing",
    total_usd: 598.00,
    items: [
      { sku: "DF-PRO-1Y", name: "DataForge Pro Seat", qty: 2, price: 299.00 }
    ],
    shipping: { carrier: "UPS", priority: "Standard" }
  },
  {
    order_no: "ORD-9003",
    customer_email: "sofia@northstar.co",
    status: "delivered",
    total_usd: 3490.00,
    items: [
      { sku: "DF-ENT-SITE", name: "DataForge Enterprise Cluster", qty: 1, price: 3490.00 }
    ],
    shipping: { carrier: "Digital", priority: "Instant" }
  }
]);
db.orders.createIndex({ order_no: 1 }, { unique: true, name: "idx_orders_no_uniq" });
db.orders.createIndex({ status: 1, total_usd: -1 }, { name: "idx_orders_status_total" });
