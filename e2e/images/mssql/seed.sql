CREATE DATABASE shop;
GO
USE shop;
GO
CREATE TABLE dbo.orders (id int PRIMARY KEY, name nvarchar(64));
CREATE TABLE dbo.t (a int);
CREATE SEQUENCE dbo.seq START WITH 1;
INSERT INTO dbo.orders SELECT n, CONCAT('Order ', n) FROM (SELECT TOP 20 ROW_NUMBER() OVER (ORDER BY (SELECT 1)) AS n FROM sys.all_objects) AS numbers;
CREATE LOGIN agent_ro WITH PASSWORD = '$(ro)';
CREATE LOGIN agent_rw WITH PASSWORD = '$(rw)';
CREATE LOGIN agent_test WITH PASSWORD = '$(test)';
CREATE USER agent_ro FOR LOGIN agent_ro;
CREATE USER agent_rw FOR LOGIN agent_rw;
CREATE USER agent_test FOR LOGIN agent_test;
ALTER ROLE db_datareader ADD MEMBER agent_ro;
ALTER ROLE db_datareader ADD MEMBER agent_rw;
ALTER ROLE db_datawriter ADD MEMBER agent_rw;
ALTER ROLE db_owner ADD MEMBER agent_test;
GO
USE master;
GO
GRANT VIEW SERVER STATE TO agent_ro;
GO
