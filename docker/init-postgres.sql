-- Copyright (c) 2026 Sudesh
-- SPDX-License-Identifier: MIT

CREATE TABLE departments (
    department_id SERIAL PRIMARY KEY,
    name VARCHAR(80) NOT NULL UNIQUE,
    budget NUMERIC(12, 2) NOT NULL,
    active BOOLEAN NOT NULL DEFAULT TRUE
);

CREATE TABLE employees (
    employee_id SERIAL PRIMARY KEY,
    department_id INT NOT NULL REFERENCES departments(department_id),
    full_name VARCHAR(120) NOT NULL,
    email VARCHAR(160) NOT NULL UNIQUE,
    role_title VARCHAR(100) NOT NULL,
    salary NUMERIC(10, 2) NOT NULL,
    hired_on DATE NOT NULL,
    metadata JSONB
);

CREATE TABLE projects (
    project_id SERIAL PRIMARY KEY,
    department_id INT NOT NULL REFERENCES departments(department_id),
    lead_employee_id INT REFERENCES employees(employee_id),
    project_name VARCHAR(120) NOT NULL,
    status VARCHAR(32) NOT NULL,
    allocated_budget NUMERIC(12, 2) NOT NULL,
    started_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE VIEW v_department_payroll AS
SELECT
    d.name AS department,
    COUNT(e.employee_id) AS headcount,
    ROUND(AVG(e.salary), 2) AS avg_salary,
    SUM(e.salary) AS total_payroll,
    d.budget
FROM departments d
LEFT JOIN employees e ON e.department_id = d.department_id
GROUP BY d.department_id, d.name, d.budget
ORDER BY total_payroll DESC NULLS LAST;

INSERT INTO departments (name, budget, active) VALUES
    ('Platform Engineering', 1850000.00, TRUE),
    ('Data & Analytics', 1240000.00, TRUE),
    ('Product Design', 760000.00, TRUE),
    ('Cloud Security', 980000.00, TRUE);

INSERT INTO employees (department_id, full_name, email, role_title, salary, hired_on, metadata) VALUES
    (1, 'Aarav Patel', 'aarav@dataforge.dev', 'Principal Rust Engineer', 195000.00, '2023-03-15', '{"level":"L6","remote":true,"skills":["rust","postgres"]}'),
    (1, 'Maya Lin', 'maya@dataforge.dev', 'Staff Systems Engineer', 182000.00, '2023-07-01', '{"level":"L6","remote":false,"skills":["tokio","tls"]}'),
    (2, 'Liam O''Connor', 'liam@dataforge.dev', 'Lead Data Architect', 176000.00, '2024-01-10', '{"level":"L5","remote":true,"skills":["sql","analytics"]}'),
    (2, 'Sofia Rossi', 'sofia@dataforge.dev', 'Analytics Engineer', 148000.00, '2024-06-18', '{"level":"L4","remote":true}'),
    (3, 'Elena Novak', 'elena@dataforge.dev', 'Design Systems Lead', 162000.00, '2023-11-05', '{"level":"L5","tools":["figma","fluent"]}'),
    (4, 'Priya Nair', 'priya@dataforge.dev', 'Security Architect', 188000.00, '2024-02-20', '{"level":"L6","certifications":["CISSP"]}');

INSERT INTO projects (department_id, lead_employee_id, project_name, status, allocated_budget) VALUES
    (1, 1, 'DataForge Core Engine', 'Active', 420000.00),
    (1, 2, 'Zero-Copy Grid Renderer', 'Active', 290000.00),
    (2, 3, 'Auto-Charting & Profiler', 'Active', 310000.00),
    (3, 5, 'Fluent Studio Redesign', 'Completed', 185000.00),
    (4, 6, 'Schannel & SSH Tunneling', 'Active', 240000.00);
