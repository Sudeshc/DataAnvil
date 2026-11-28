-- Copyright (c) 2026 Sudesh
-- SPDX-License-Identifier: MIT

CREATE TABLE warehouses (
    warehouse_id INT AUTO_INCREMENT PRIMARY KEY,
    code VARCHAR(16) NOT NULL UNIQUE,
    city VARCHAR(80) NOT NULL,
    region VARCHAR(40) NOT NULL,
    capacity_units INT NOT NULL
);

CREATE TABLE suppliers (
    supplier_id INT AUTO_INCREMENT PRIMARY KEY,
    company_name VARCHAR(120) NOT NULL,
    country VARCHAR(60) NOT NULL,
    rating DECIMAL(3, 2) NOT NULL,
    contact_json JSON
);

CREATE TABLE inventory_items (
    item_id INT AUTO_INCREMENT PRIMARY KEY,
    warehouse_id INT NOT NULL,
    supplier_id INT NOT NULL,
    sku VARCHAR(40) NOT NULL UNIQUE,
    item_name VARCHAR(120) NOT NULL,
    quantity_on_hand INT NOT NULL,
    unit_cost DECIMAL(10, 2) NOT NULL,
    last_restocked DATE NOT NULL,
    CONSTRAINT fk_inv_warehouse FOREIGN KEY (warehouse_id) REFERENCES warehouses(warehouse_id),
    CONSTRAINT fk_inv_supplier FOREIGN KEY (supplier_id) REFERENCES suppliers(supplier_id)
);

CREATE VIEW v_warehouse_valuation AS
SELECT
    w.code,
    w.city,
    w.region,
    COUNT(i.item_id) AS sku_count,
    SUM(i.quantity_on_hand) AS total_units,
    ROUND(SUM(i.quantity_on_hand * i.unit_cost), 2) AS inventory_value
FROM warehouses w
LEFT JOIN inventory_items i ON i.warehouse_id = w.warehouse_id
GROUP BY w.warehouse_id, w.code, w.city, w.region
ORDER BY inventory_value DESC;

INSERT INTO warehouses (code, city, region, capacity_units) VALUES
    ('US-EAST-1', 'Newark', 'North America', 50000),
    ('US-WEST-2', 'Seattle', 'North America', 42000),
    ('EU-CENT-1', 'Frankfurt', 'Europe', 38000),
    ('AP-SOUTH-1', 'Bengaluru', 'Asia Pacific', 45000);

INSERT INTO suppliers (company_name, country, rating, contact_json) VALUES
    ('Nordic Silicon AB', 'Sweden', 4.92, '{"email":"ops@nordicsilicon.se","sla_days":3}'),
    ('Pacific Precision Ltd', 'Japan', 4.85, '{"email":"supply@pacificprecision.jp","sla_days":4}'),
    ('Cascade Optics Inc', 'United States', 4.78, '{"email":"orders@cascadeoptics.com","sla_days":2}');

INSERT INTO inventory_items (warehouse_id, supplier_id, sku, item_name, quantity_on_hand, unit_cost, last_restocked) VALUES
    (1, 3, 'NVME-4TB-PRO', 'Enterprise NVMe 4TB Gen5', 320, 289.50, '2026-11-10'),
    (1, 1, 'NIC-100G-DUAL', 'Dual-Port 100GbE SFP28 Card', 85, 640.00, '2026-11-14'),
    (2, 2, 'PANEL-OLED-32', '4K 144Hz OLED Studio Panel', 140, 515.00, '2026-11-18'),
    (3, 1, 'CPU-EPYC-96', 'Server Compute Module 96C', 42, 3150.00, '2026-11-08'),
    (4, 2, 'SWITCH-TOR-48', 'Top-of-Rack 48P L3 Switch', 64, 1890.00, '2026-11-21');
