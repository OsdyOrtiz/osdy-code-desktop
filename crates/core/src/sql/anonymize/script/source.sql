
CREATE DATABASE osdy_e_src COLLATE Modern_Spanish_CI_AS;
GO
ALTER DATABASE osdy_e_src SET RECOVERY SIMPLE;
GO
USE osdy_e_src;
GO
IF DB_NAME() <> N'osdy_e_src' SET NOEXEC ON;
GO
CREATE SCHEMA [ven]]ta's];
GO
CREATE SEQUENCE dbo.s_recibos AS int START WITH 1 INCREMENT BY 1 MINVALUE 1 NO CACHE;
GO
CREATE FUNCTION dbo.f_corto (@t nvarchar(120)) RETURNS nvarchar(12) WITH SCHEMABINDING AS
BEGIN
    RETURN LEFT(@t, 12);
END;
GO
CREATE TABLE dbo.clientes (
    Id int IDENTITY(1,1) NOT NULL CONSTRAINT PK_clientes PRIMARY KEY CLUSTERED,
    RTN varchar(40) NOT NULL CONSTRAINT UQ_rtn UNIQUE NONCLUSTERED,
    Nombre nvarchar(120) NOT NULL,
    Correo nvarchar(100) NULL,
    Telefono varchar(40) NULL,
    Direccion nvarchar(200) NULL,
    Nacimiento date NULL,
    Corto AS (dbo.f_corto(Nombre)),
    Version rowversion NOT NULL,
    Serie char(3) NULL,
    Numero int NULL,
    CONSTRAINT CK_rtn CHECK (LEN(RTN) >= 4),
    CONSTRAINT CK_correo CHECK (Correo NOT LIKE N'%.invalid'));
CREATE UNIQUE NONCLUSTERED INDEX UX_correo ON dbo.clientes (Correo) WHERE Correo IS NOT NULL;
CREATE NONCLUSTERED INDEX IX_nombre ON dbo.clientes (Nombre) INCLUDE (Telefono);
CREATE TABLE dbo.contratos (
    Serie char(3) NOT NULL,
    Numero int NOT NULL,
    ClienteRTN varchar(40) NOT NULL CONSTRAINT FK_contrato_cliente REFERENCES dbo.clientes (RTN),
    Firmante nvarchar(120) NULL,
    Monto decimal(18,2) NOT NULL,
    Firma datetime NULL,
    CONSTRAINT PK_contratos PRIMARY KEY CLUSTERED (Serie, Numero));
ALTER TABLE dbo.clientes ADD CONSTRAINT FK_cliente_contrato
    FOREIGN KEY (Serie, Numero) REFERENCES dbo.contratos (Serie, Numero);
CREATE TABLE dbo.pagos (
    PagoId bigint IDENTITY(100,5) NOT NULL CONSTRAINT PK_pagos PRIMARY KEY NONCLUSTERED,
    Serie char(3) NOT NULL,
    Numero int NOT NULL,
    Recibo int NOT NULL CONSTRAINT DF_recibo DEFAULT (NEXT VALUE FOR dbo.s_recibos),
    Fecha datetime2(0) NOT NULL,
    Cuenta bigint NULL,
    Pagador nvarchar(120) NULL,
    CONSTRAINT FK_pago_contrato FOREIGN KEY (Serie, Numero)
        REFERENCES dbo.contratos (Serie, Numero) ON DELETE CASCADE);
CREATE CLUSTERED INDEX CX_pagos ON dbo.pagos (Fecha);
CREATE UNIQUE NONCLUSTERED INDEX UX_pago ON dbo.pagos (Serie, Numero, Cuenta);
CREATE TABLE dbo.notas (
    Id int IDENTITY(1,1) NOT NULL CONSTRAINT PK_notas PRIMARY KEY CLUSTERED,
    ClienteId int NOT NULL CONSTRAINT FK_nota_cliente REFERENCES dbo.clientes (Id),
    Origen nvarchar(60) NULL,
    Texto nvarchar(max) NULL,
    Privada nvarchar(max) NULL,
    Empresa nvarchar(100) NULL,
    Extra xml NULL);
CREATE TABLE dbo.sueldos (
    Id int NOT NULL CONSTRAINT PK_sueldos PRIMARY KEY CLUSTERED,
    Empleado nvarchar(120) NOT NULL,
    Salario money NOT NULL,
    Desde datetime2(7) GENERATED ALWAYS AS ROW START NOT NULL,
    Hasta datetime2(7) GENERATED ALWAYS AS ROW END NOT NULL,
    PERIOD FOR SYSTEM_TIME (Desde, Hasta))
WITH (SYSTEM_VERSIONING = ON (HISTORY_TABLE = dbo.sueldos_historia));
CREATE TABLE [ven]]ta's].[usu'ari]]os] (
    Id uniqueidentifier NOT NULL CONSTRAINT DF_id DEFAULT (NEWID()) CONSTRAINT PK_usuarios PRIMARY KEY CLUSTERED,
    Nombre nvarchar(60) NULL,
    [Ape'lli]]do] nvarchar(60) NULL,
    Correo varchar(80) NULL,
    Clave varbinary(64) NOT NULL,
    Sucursal tinyint NOT NULL,
    Codigo varchar(40) NOT NULL,
    CONSTRAINT [UQ_co]]digo] UNIQUE NONCLUSTERED (Sucursal, Codigo));
CREATE TABLE dbo.trampas (
    Id int IDENTITY(1,1) NOT NULL CONSTRAINT PK_trampas PRIMARY KEY CLUSTERED,
    Fecha1 date NULL,
    Codigo nvarchar(20) NULL,
    Griego nvarchar(120) NULL,
    Largo nvarchar(450) NULL,
    Huella binary(20) NOT NULL,
    Cirilico varchar(80) COLLATE Cyrillic_General_CI_AS NULL,
    Telefono varchar(40) NULL,
    Estado nvarchar(60) NOT NULL,
    Nota nvarchar(60) NULL CONSTRAINT DF_nota DEFAULT (N'Karla OSDYQUEDA Banegas'),
    Aviso AS (N'Atiende Karla OSDYQUEDA Banegas'),
    CONSTRAINT CK_trampas CHECK (Id <> 20010045017));
CREATE TABLE dbo.zonas (Zona varchar(20) COLLATE Latin1_General_CI_AI NOT NULL CONSTRAINT PK_zonas PRIMARY KEY CLUSTERED);
CREATE TABLE dbo.rutas (Zona varchar(20) COLLATE Latin1_General_CI_AI NOT NULL CONSTRAINT FK_ruta_zona REFERENCES dbo.zonas (Zona));
CREATE TABLE dbo.solo_version (Version rowversion NOT NULL);
CREATE TABLE dbo.solo_id (Id int IDENTITY(1,1) NOT NULL);
CREATE SYNONYM dbo.y_clientes FOR osdy_e_src.dbo.clientes;
GO
INSERT INTO dbo.clientes (RTN, Nombre, Correo, Telefono, Direccion, Nacimiento) VALUES
('OSDYMARCA-0801-1985-02341', N'Ana OSDYMARCA Mejía', N'ana.OSDYMARCA@ejemplo.hn', '+504 9987-1204', N'Col. OSDYMARCA, casa 1', '19850314'),
('OSDYMARCA-0501-1990-11827', N'Karla OSDYQUEDA Banegas', N'karla.OSDYMARCA@ejemplo.hn', '(504) 2232-4415', N'Bo. OSDYMARCA, casa 2', '19900101'),
('osdymarca-1804-1978-00563', N'ANA OSDYMARCA MEJÍA', N'otra.OSDYMARCA@ejemplo.hn', '2232-4415', NULL, '19850314'),
('OSDYMARCA 7', N'Óscar OSDYMARCA', NULL, 'OSDYMARCA 3318-0972', N'', '19000101'),
('OSDYMARCA-9', N'', NULL, '   ', N'Res. OSDYMARCA', NULL);
INSERT INTO dbo.contratos (Serie, Numero, ClienteRTN, Firmante, Monto, Firma) VALUES
('A-1', 1, 'OSDYMARCA-0801-1985-02341', N'Ana OSDYMARCA Mejía', 31750.00, '20240131 10:20:30.123'),
('A-1', 2, 'OSDYMARCA-0501-1990-11827', N'Firmante OSDYMARCA', 1200.50, '20240229'),
('B-2', 1, 'osdymarca-1804-1978-00563', NULL, 0, NULL);
UPDATE dbo.clientes SET Serie = 'A-1', Numero = 1 WHERE Id = 1;
UPDATE dbo.clientes SET Serie = 'B-2', Numero = 1 WHERE Id = 3;
INSERT INTO dbo.pagos (Serie, Numero, Fecha, Cuenta, Pagador) VALUES
('A-1', 1, '2024-02-01', 20010045017, N'Ana OSDYMARCA Mejía'),
('A-1', 1, '2024-03-01', 20010045018, N'Pagador OSDYMARCA Uno'),
('A-1', 2, '2024-02-01', 20010045017, N''),
('B-2', 1, '2024-02-02', NULL, NULL);
INSERT INTO dbo.notas (ClienteId, Origen, Texto, Privada, Empresa, Extra) VALUES
(1, N'web', N'Llamar a karla osdyqueda, al (504) 2232-4415.', N'OSDYMARCA secreto', N'Comercial OSDYMARCA', N'<a>OSDYMARCA</a>'),
(2, N'99871204', N'Pagó a la cuenta 2001-0045-017 el 2024-02-01.', NULL, N'Comercial OSDYMARCA', NULL),
(3, NULL, N'Escribir a alguien@ejemplo.hn', N'', N'Talleres OSDYMARCA', NULL),
(4, N'web', N'Nada que decir de nadie', N'otro OSDYMARCA', NULL, N'<b/>');
DELETE FROM dbo.notas WHERE Id = 4;
INSERT INTO dbo.sueldos (Id, Empleado, Salario) VALUES (1, N'Ana OSDYMARCA Mejía', 31750.25), (2, N'Otro OSDYMARCA Más', 18000);
UPDATE dbo.sueldos SET Salario = 33000 WHERE Id = 1;
INSERT INTO [ven]]ta's].[usu'ari]]os] (Nombre, [Ape'lli]]do], Correo, Clave, Sucursal, Codigo) VALUES
(N'OSDYMARCA', N'OSDYMARCA', 'ANA.OSDYMARCA@EJEMPLO.HN', CONVERT(varbinary(64), N'OSDYMARCA'), 1, 'OSDYMARCA-001'),
(N'Luis OSDYMARCA', N'OSDYMARCA Paz', NULL, CONVERT(varbinary(64), 'OSDYMARCA'), 1, 'OSDYMARCA-002'),
(NULL, N'', '', 0x, 2, 'OSDYMARCA-001');
INSERT INTO dbo.trampas (Fecha1, Codigo, Griego, Largo, Huella, Cirilico, Telefono, Estado, Nota) VALUES
('19850314', N'Ñ-12345678', N'Ελένη OSDYMARCA Παππά', N'OSDYMARCA ' + REPLICATE(N'x', 388) + NCHAR(55357) + NCHAR(56832),
 CONVERT(binary(20), N'OSDYMARCA'), 'Bo. OSDYMARCA, casa 2', '(504) 2232-44150', N'Entregado a Karla OSDYQUEDA Banegas', NULL),
('19720229', N'ñ-87654321', N'Иван OSDYMARCA Петров', NULL, 0x, NULL, NULL, N'Pendiente', NULL);
INSERT INTO dbo.trampas (Fecha1, Huella, Estado, Nota)
SELECT TOP (19) DATEADD(year, -ROW_NUMBER() OVER (ORDER BY (SELECT 1)), '20010602'), 0x, N'Pedido en camino', NULL FROM sys.all_columns;
INSERT INTO dbo.zonas (Zona) VALUES ('OSDYMARCÁ-1'), ('OSDYMARCA-2');
INSERT INTO dbo.rutas (Zona) VALUES ('osdymarca-1'), ('OSDYMARCA-2'), ('OSDYMÁRCA-2');
INSERT INTO dbo.solo_version DEFAULT VALUES;
INSERT INTO dbo.solo_version DEFAULT VALUES;
INSERT INTO dbo.solo_id DEFAULT VALUES;
INSERT INTO dbo.solo_id DEFAULT VALUES;
INSERT INTO dbo.solo_id DEFAULT VALUES;
DELETE FROM dbo.solo_id WHERE Id = 3;
GO
CREATE PROCEDURE dbo.p_otra AS SELECT Nombre FROM osdy_e_src.dbo.clientes;
GO
CREATE PROCEDURE dbo.p_dinamica @t sysname AS
DECLARE @sql nvarchar(max) = N'SELECT * FROM ' + QUOTENAME(@t);
EXEC (@sql);
GO
CREATE VIEW dbo.v_clientes AS
SELECT c.Id, c.Nombre, k.Monto
FROM dbo.clientes AS c JOIN dbo.contratos AS k ON k.ClienteRTN = c.RTN;
GO
SET QUOTED_IDENTIFIER OFF;
GO
CREATE PROCEDURE dbo.p_cliente @rtn varchar(40) AS
/* a comment with a line of its own:
GO.
*/
-- Lo pidió Karla OSDYQUEDA Banegas.
SELECT Id, Nombre, "it's fine" AS nota FROM dbo.clientes WHERE RTN = @rtn;
GO
SET QUOTED_IDENTIFIER ON;
GO
CREATE TRIGGER dbo.tr_clientes ON dbo.clientes AFTER INSERT AS
INSERT INTO dbo.notas (ClienteId, Texto) SELECT Id, N'Alta por el disparador' FROM inserted;
GO
CREATE TRIGGER tr_marca ON DATABASE FOR DROP_EXTENDED_PROPERTY AS
BEGIN
    RAISERROR(N'A trigger of the database ran too early.', 16, 1);
    ROLLBACK;
END;
GO
