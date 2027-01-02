variable "name" { type = string }
variable "instance_class" { type = string }
variable "allocated_storage" { type = number }
variable "deletion_protection" { type = bool }
variable "backup_days" { type = number }

resource "aws_db_instance" "this" {
  identifier              = var.name
  engine                  = "postgres"
  engine_version          = "16.3"
  instance_class          = var.instance_class
  allocated_storage       = var.allocated_storage
  storage_type            = "gp3"
  deletion_protection     = var.deletion_protection
  backup_retention_period = var.backup_days
  skip_final_snapshot     = false
}
