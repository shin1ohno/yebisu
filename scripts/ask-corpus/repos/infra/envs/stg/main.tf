terraform {
  required_version = ">= 1.7"
  backend "s3" {
    bucket = "example-tfstate"
    key    = "stg/terraform.tfstate"
    region = "ap-northeast-1"
  }
}

module "db" {
  source              = "../../modules/db"
  name                = "orders-stg"
  instance_class      = "db.t4g.medium"
  allocated_storage   = 20
  deletion_protection = false
  backup_days         = 1
}

resource "aws_s3_bucket" "receipts" {
  bucket = "example-stg-receipts"

  lifecycle {
    prevent_destroy = false
  }
}
