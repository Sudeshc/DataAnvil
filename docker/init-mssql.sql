-- Copyright (c) 2026 Sudesh
-- SPDX-License-Identifier: MIT

IF DB_ID('dataforge_demo') IS NULL
    CREATE DATABASE dataforge_demo;
GO
USE dataforge_demo;
GO

IF OBJECT_ID('dbo.v_region_sales', 'V') IS NOT NULL DROP VIEW dbo.v_region_sales;
IF OBJECT_ID('dbo.invoices', 'U') IS NOT NULL DROP TABLE dbo.invoices;
IF OBJECT_ID('dbo.accounts', 'U') IS NOT NULL DROP TABLE dbo.accounts;
IF OBJECT_ID('dbo.regions', 'U') IS NOT NULL DROP TABLE dbo.regions;
GO

CREATE TABLE dbo.regions (
    region_id INT IDENTITY(1,1) PRIMARY KEY,
    region_code NVARCHAR(16) NOT NULL UNIQUE,
    region_name NVARCHAR(80) NOT NULL,
    currency_code NVARCHAR(8) NOT NULL
);

CREATE TABLE dbo.accounts (
    account_id INT IDENTITY(1,1) PRIMARY KEY,
    region_id INT NOT NULL CONSTRAINT fk_accounts_region REFERENCES dbo.regions(region_id),
    account_name NVARCHAR(120) NOT NULL,
    industry NVARCHAR(60) NOT NULL,
    is_active BIT NOT NULL DEFAULT 1,
    created_on DATE NOT NULL
);

CREATE TABLE dbo.invoices (
    invoice_id INT IDENTITY(1,1) PRIMARY KEY,
    account_id INT NOT NULL CONSTRAINT fk_invoices_account REFERENCES dbo.accounts(account_id),
    invoice_number NVARCHAR(32) NOT NULL UNIQUE,
    issued_date DATE NOT NULL,
    amount_usd DECIMAL(12, 2) NOT NULL,
    status NVARCHAR(24) NOT NULL
);
GO

CREATE VIEW dbo.v_region_sales AS
SELECT
    r.region_code,
    r.region_name,
    COUNT(i.invoice_id) AS invoice_count,
    SUM(i.amount_usd) AS total_revenue_usd
FROM dbo.regions r
JOIN dbo.accounts a ON a.region_id = r.region_id
JOIN dbo.invoices i ON i.account_id = a.account_id
GROUP BY r.region_code, r.region_name;
GO

INSERT INTO dbo.regions (region_code, region_name, currency_code) VALUES
    ('NA', 'North America', 'USD'),
    ('EMEA', 'Europe & Middle East', 'EUR'),
    ('APAC', 'Asia Pacific', 'USD');

INSERT INTO dbo.accounts (region_id, account_name, industry, is_active, created_on) VALUES
    (1, 'Apex Financial Group', 'FinTech', 1, '2025-02-10'),
    (1, 'Horizon Cloud Labs', 'Software', 1, '2025-05-19'),
    (2, 'EuroGrid Energy GmbH', 'Energy', 1, '2025-07-04'),
    (3, 'Sakura Robotics KK', 'Manufacturing', 1, '2025-09-12');

INSERT INTO dbo.invoices (account_id, invoice_number, issued_date, amount_usd, status) VALUES
    (1, 'INV-2026-1001', '2026-08-05', 48500.00, 'Paid'),
    (2, 'INV-2026-1002', '2026-09-12', 31200.00, 'Paid'),
    (3, 'INV-2026-1003', '2026-10-01', 62400.00, 'Paid'),
    (4, 'INV-2026-1004', '2026-10-22', 41800.00, 'Open'),
    (1, 'INV-2026-1005', '2026-11-15', 54000.00, 'Open');
GO
