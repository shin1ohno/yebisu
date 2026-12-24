terraform {
  required_version = ">= 1.7"
  backend "s3" {
    bucket = "example-tfstate"
    key    = "prod/terraform.tfstate"
    region = "ap-northeast-1"
  }
}

module "db" {
  source              = "../../modules/db"
  name                = "orders-prod"
  instance_class      = "db.r6g.large"
  allocated_storage   = 200
  deletion_protection = true
  backup_days         = 14
}

resource "aws_s3_bucket" "receipts" {
  bucket = "example-prod-receipts"

  lifecycle {
    prevent_destroy = true
  }
}
